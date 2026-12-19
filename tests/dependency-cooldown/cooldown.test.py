"""Dependency-release cooldown policy (issue #241).

Every package manager this repository uses must refuse dependency versions
published less than seven days ago, so a freshly compromised release cannot be
picked up before the ecosystem has had time to notice it.

* npm projects opt in with ``min-release-age`` in a project-level ``.npmrc``.
  npm only reads the ``.npmrc`` that sits next to ``package.json``; it does not
  walk parent directories, so every npm project needs its own file.
* uv reads ``exclude-newer`` from the nearest ``uv.toml``/``pyproject.toml``, so
  the repository-root ``uv.toml`` covers every uv command run in this checkout.
* Cargo, Go modules, Nix flake inputs, and GitHub Actions have no local
  release-age control, so Dependabot owns their window: each of those manifests
  must be covered by a Dependabot update entry whose
  ``cooldown.default-days`` is at least seven.

Exception: the agentmemory vendored npm projects are hand-pinned against the
patched fork (``PINNED_NPM_DIRECTORIES``), so they keep their ``.npmrc`` but
must stay out of Dependabot's npm entries.

Vendored lockfiles that have no manifest next to them (for example the
upstream ``package-lock.json`` copies under ``flakes/pi/pkgs/pi-lens``) are pinned
snapshots: nothing resolves a version there, so no package-manager config
applies.

The assertions are offline and run from ``nix flake check``.
"""

import importlib.util
import os
import pathlib
import re
import tomllib
import unittest

ROOT = pathlib.Path(__file__).resolve().parents[2]
DEPENDABOT = ROOT / ".github" / "dependabot.yml"
ACTIONS_LOCK = ROOT / ".github" / "workflows" / "actions.lock"
NPMRC_KEY = "min-release-age"
COOLDOWN_DAYS = 7

# Vendored npm projects whose lockfiles are hand-pinned against the patched
# agentmemory fork (iii-sdk 0.19.7). They keep their .npmrc, but Dependabot must
# not open version bumps for them, so they are exempt from npm coverage.
PINNED_NPM_DIRECTORIES = frozenset((
    "/flakes/agentmemory/pkgs/agentmemory-deps",
    "/flakes/agentmemory/pkgs/obsidian-importer-deps",
))

# Directories that hold tool state or dependency trees rather than repository
# manifests (``result``/``result-1`` symlink into the Nix store). Managed
# worktrees under ``.worktrees/`` replicate tracked manifests, not repo sources.
SKIP_DIRS = {".git", ".direnv", ".worktrees", "node_modules", "result"}


def posix(path):
    """Render ``path`` as a repository-relative POSIX path (``/`` for the root)."""
    relative = path.relative_to(ROOT).as_posix()
    return "/" if relative == "." else "/" + relative


def walk_manifests(name):
    """Yield every directory below the root that contains a file called ``name``."""
    for dirpath, dirnames, filenames in os.walk(ROOT):
        dirnames[:] = sorted(
            directory
            for directory in dirnames
            if directory not in SKIP_DIRS and not directory.startswith("result-")
        )
        if name in filenames:
            yield pathlib.Path(dirpath)


def unquote(value):
    value = value.strip()
    if len(value) >= 2 and value[0] == value[-1] and value[0] in "'\"":
        return value[1:-1]
    return value


def parse_dependabot(text):
    """Parse ``.github/dependabot.yml`` into update entries.

    Only the block structure this file uses is interpreted (``updates`` list
    items, ``directory``/``directories``, ``cooldown``, and the group names with
    their ``patterns``), which keeps the policy check dependency-free inside the
    Nix sandbox.
    """
    entries = []
    entry = None
    section = None
    group = None
    for raw in text.splitlines():
        if not raw.strip() or raw.lstrip().startswith("#"):
            continue
        indent = len(raw) - len(raw.lstrip())
        line = raw.strip()
        if line.startswith("- "):
            item = line[2:].strip()
            if indent == 2 and item.startswith("package-ecosystem:"):
                entry = {
                    "ecosystem": unquote(item.partition(":")[2]),
                    "directories": [],
                    "directory": None,
                    "cooldown": {},
                    "groups": {},
                }
                entries.append(entry)
                section = None
                group = None
            elif indent == 6 and section == "directories" and entry is not None:
                entry["directories"].append(unquote(item))
            elif indent == 10 and section == "groups" and entry is not None and group is not None:
                entry["groups"][group].append(unquote(item))
            continue
        if entry is None:
            continue
        key, _, value = line.partition(":")
        key, value = key.strip(), unquote(value)
        if indent == 4:
            if value:
                entry[key] = value
                section = None
            else:
                section = key
            group = None
            continue
        if indent == 6 and section == "cooldown":
            entry["cooldown"][key] = value
        elif indent == 6 and section == "groups":
            group = key
            entry["groups"].setdefault(group, [])
    return entries


def parse_npmrc(text):
    settings = {}
    for line in text.splitlines():
        line = line.split("#", 1)[0].split(";", 1)[0].strip()
        if not line or "=" not in line:
            continue
        key, _, value = line.partition("=")
        settings[key.strip().lower()] = unquote(value)
    return settings


def duration_days(value):
    """Return ``value`` as a number of days, or ``None`` when it is not a duration.

    Accepts the friendly and ISO 8601 forms uv documents for ``exclude-newer``.
    """
    friendly = re.fullmatch(r"\s*(\d+)\s*(hours?|days?|weeks?)\s*", value or "")
    if friendly:
        amount = int(friendly.group(1))
        unit = friendly.group(2).rstrip("s")
        return {"hour": amount / 24, "day": amount, "week": amount * 7}[unit]
    iso = re.fullmatch(r"P(?:(\d+)W)?(?:(\d+)D)?", (value or "").strip())
    if iso and (iso.group(1) or iso.group(2)):
        return int(iso.group(1) or 0) * 7 + int(iso.group(2) or 0)
    return None


def load_flake_scope():
    """Load the shared area manifest-coverage rule from ``scripts/``."""
    script = ROOT / "scripts" / "flake-scope.py"
    spec = importlib.util.spec_from_file_location("flake_scope", script)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def uv_config_for(directory):
    """Return the uv config file that governs ``directory`` or ``None``."""
    current = directory
    while True:
        for candidate in ("uv.toml", "pyproject.toml"):
            path = current / candidate
            if path.is_file():
                return path
        if current == ROOT:
            return None
        current = current.parent


class DependencyCooldownTests(unittest.TestCase):
    def setUp(self):
        self.entries = parse_dependabot(DEPENDABOT.read_text())

    def entry_for(self, ecosystem, directory):
        wanted = posix(directory)
        for entry in self.entries:
            if entry["ecosystem"] != ecosystem:
                continue
            covered = list(entry["directories"])
            if entry.get("directory"):
                covered.append(entry["directory"])
            if wanted in covered:
                return entry
        return None

    def assert_covers(self, ecosystem, directory):
        entry = self.entry_for(ecosystem, directory)
        self.assertIsNotNone(
            entry,
            "%s is not covered by a Dependabot %s entry" % (posix(directory), ecosystem),
        )
        days = entry["cooldown"].get("default-days")
        self.assertIsNotNone(
            days,
            "Dependabot %s entry for %s has no cooldown"
            % (ecosystem, posix(directory)),
        )
        self.assertGreaterEqual(
            int(days),
            COOLDOWN_DAYS,
            "Dependabot %s entry for %s cools down for %s days, expected at least %d"
            % (ecosystem, posix(directory), days, COOLDOWN_DAYS),
        )

    def test_every_dependabot_update_entry_has_a_seven_day_cooldown(self):
        self.assertTrue(self.entries, "%s defines no update entries" % DEPENDABOT)
        for entry in self.entries:
            with self.subTest(ecosystem=entry["ecosystem"]):
                days = entry["cooldown"].get("default-days")
                self.assertIsNotNone(
                    days,
                    "Dependabot %s entry has no cooldown"
                    % entry["ecosystem"],
                )
                self.assertGreaterEqual(int(days), COOLDOWN_DAYS)

    def test_every_npm_project_pins_the_seven_day_release_age(self):
        projects = list(walk_manifests("package.json"))
        self.assertTrue(projects, "no npm projects found in the repository")
        for project in projects:
            with self.subTest(project=posix(project)):
                npmrc = project / ".npmrc"
                self.assertTrue(
                    npmrc.is_file(),
                    "%s has no .npmrc; npm only reads the .npmrc next to "
                    "package.json, so each project must pin %s"
                    % (posix(project), NPMRC_KEY),
                )
                days = parse_npmrc(npmrc.read_text()).get(NPMRC_KEY)
                self.assertIsNotNone(
                    days,
                    "%s does not set %s" % (posix(npmrc), NPMRC_KEY),
                )
                self.assertGreaterEqual(int(days), COOLDOWN_DAYS)
                if posix(project) not in PINNED_NPM_DIRECTORIES:
                    self.assert_covers("npm", project)

    def test_pinned_npm_projects_are_not_dependabot_covered(self):
        """Hand-pinned agentmemory locks must stay out of Dependabot's npm entries."""
        for directory in sorted(PINNED_NPM_DIRECTORIES):
            with self.subTest(directory=directory):
                self.assertIsNone(
                    self.entry_for("npm", ROOT / directory.lstrip("/")),
                    "%s is hand-pinned but still covered by a Dependabot npm entry"
                    % directory,
                )

    def test_every_cargo_manifest_is_dependabot_covered(self):
        manifests = list(walk_manifests("Cargo.toml"))
        self.assertTrue(manifests, "no Cargo manifests found in the repository")
        for manifest in manifests:
            with self.subTest(manifest=posix(manifest)):
                self.assert_covers("cargo", manifest)

    def test_every_go_module_with_dependencies_is_dependabot_covered(self):
        modules = [
            module
            for module in walk_manifests("go.mod")
            if re.search(r"^\s*require\b", (module / "go.mod").read_text(), re.M)
        ]
        self.assertTrue(modules, "no Go module with dependencies found")
        for module in modules:
            with self.subTest(module=posix(module)):
                self.assert_covers("gomod", module)

    def test_nix_flake_inputs_are_dependabot_covered(self):
        self.assertTrue((ROOT / "flake.nix").is_file(), "flake.nix is missing")
        self.assert_covers("nix", ROOT)

    def test_nix_updates_are_grouped_into_one_pull_request(self):
        """Shared pins must move in one PR: one lock per PR can never merge."""
        entry = self.entry_for("nix", ROOT)
        self.assertIsNotNone(entry, "/ is not covered by a Dependabot nix entry")
        groups = (entry or {}).get("groups") or {}
        patterns = [pattern for group in groups.values() for pattern in group]
        self.assertIn(
            "*",
            patterns,
            "the Dependabot nix entry declares no group covering every directory; "
            "a shared pin bump would split into unmergeable per-lock PRs",
        )

    def test_every_area_and_nested_lock_and_manifest_is_dependabot_covered(self):
        scope = load_flake_scope()
        directories = scope.lock_manifest_directories(ROOT)
        self.assertTrue(directories, "no flake lock+manifest pairs found under flakes/")
        for directory in directories:
            with self.subTest(directory=posix(directory)):
                self.assertTrue(
                    (directory / "flake.nix").is_file(),
                    "%s has no flake.nix manifest" % posix(directory),
                )
                self.assertTrue(
                    (directory / "flake.lock").is_file(),
                    "%s has no flake.lock; Dependabot nix needs the pair"
                    % posix(directory),
                )
                self.assert_covers("nix", directory)

    def test_nested_area_lock_manifest_pairs_are_discovered(self):
        scope = load_flake_scope()
        discovered = {posix(path) for path in scope.lock_manifest_directories(ROOT)}
        self.assertIn(
            "/flakes/fly/tests/consumer",
            discovered,
            "nested area consumer lock+manifest pair is not discovered",
        )
        self.assertIsNotNone(
            self.entry_for("nix", ROOT / "flakes" / "fly" / "tests" / "consumer"),
            "nested area consumer lock is not covered by a Dependabot nix entry",
        )

    def test_area_manifest_coverage_rule_rejects_uncovered_or_young_pins(self):
        scope = load_flake_scope()
        root_only = (
            "version: 2\n"
            "updates:\n"
            "  - package-ecosystem: nix\n"
            "    directory: /\n"
            "    cooldown:\n"
            "      default-days: 7\n"
        )
        errors = scope.manifest_coverage_errors(["fly"], root_only)
        self.assertTrue(any("fly" in error and "Dependabot" in error for error in errors))
        young = root_only + (
            "  - package-ecosystem: nix\n"
            "    directory: /flakes/fly\n"
            "    cooldown:\n"
            "      default-days: 3\n"
        )
        errors = scope.manifest_coverage_errors(["fly"], young)
        self.assertTrue(any("cools down for 3 days" in error for error in errors))
        covered = root_only + (
            "  - package-ecosystem: nix\n"
            "    directory: /flakes/fly\n"
            "    cooldown:\n"
            "      default-days: 7\n"
        )
        self.assertEqual(scope.manifest_coverage_errors(["fly"], covered), [])

    def test_github_actions_are_dependabot_covered(self):
        workflows = ROOT / ".github" / "workflows"
        self.assertTrue(
            any(workflows.glob("*.yml")) or any(workflows.glob("*.yaml")),
            "%s has no workflow files" % workflows.relative_to(ROOT),
        )
        self.assert_covers("github-actions", ROOT)

    def test_actions_lock_covers_every_workflow_action(self):
        self.assertTrue(ACTIONS_LOCK.is_file(), "%s is missing" % posix(ACTIONS_LOCK))
        lock = ACTIONS_LOCK.read_text()
        sections = re.search(
            r"(?ms)^workflows:\n(.*?)^dependencies:\n(.*)", lock
        )
        if sections is None:
            self.fail("%s has invalid lockfile sections" % posix(ACTIONS_LOCK))
        workflows_section, dependencies_section = sections.groups()
        workflow_dir = ROOT / ".github" / "workflows"
        workflows = sorted(
            list(workflow_dir.glob("*.yml")) + list(workflow_dir.glob("*.yaml"))
        )
        lock_workflows = set(re.findall(r"(?m)^    '([^']+)':$", workflows_section))
        self.assertEqual(
            lock_workflows,
            {posix(workflow)[1:] for workflow in workflows},
            "%s workflow inventory does not match the checked-in workflows"
            % posix(ACTIONS_LOCK),
        )
        for workflow in workflows:
            with self.subTest(workflow=posix(workflow)):
                workflow_lock = re.search(
                    r"(?ms)^    '%s':\n((?:        - '[^']+'\n)+)"
                    % re.escape(posix(workflow)[1:]),
                    workflows_section,
                )
                if workflow_lock is None:
                    self.fail("%s has no lockfile entry" % posix(workflow))
                locked_refs = set(re.findall(r"'([^']+)'", workflow_lock.group(1)))
                refs = re.findall(
                    r"(?m)^[ \t]{6,}(?:-[ \t]+)?uses:[ \t]*([^\s#]+)",
                    workflow.read_text(),
                )
                for ref in refs:
                    if ref.startswith(("./", "$/", "docker://")):
                        continue
                    with self.subTest(workflow=posix(workflow), ref=ref):
                        action, separator, version = ref.rpartition("@")
                        self.assertTrue(separator, "invalid action ref %r" % ref)
                        repo = "/".join(action.split("/")[:2])
                        locked_ref = "%s@%s" % (repo, version)
                        self.assertIn(
                            locked_ref,
                            locked_refs,
                            "%s is not covered by %s" % (ref, posix(ACTIONS_LOCK)),
                        )
                        dependency = re.search(
                            r"(?ms)^    '%s':\n((?:        [^\n]+\n)+)"
                            % re.escape(locked_ref),
                            dependencies_section,
                        )
                        if dependency is None:
                            self.fail("%s has no lock entry" % locked_ref)
                        self.assertRegex(
                            dependency.group(1),
                            r"(?m)^        commit: 'sha1-[0-9a-f]{40}'$",
                            "%s is not locked to a full commit" % locked_ref,
                        )
                        self.assertRegex(
                            dependency.group(1),
                            r"(?m)^        owner_id: \d+$",
                            "%s has no owner identity" % locked_ref,
                        )
                        self.assertRegex(
                            dependency.group(1),
                            r"(?m)^        repo_id: \d+$",
                            "%s has no repository identity" % locked_ref,
                        )

    def test_uv_uses_the_seven_day_exclude_newer(self):
        config = ROOT / "uv.toml"
        self.assertTrue(
            config.is_file(),
            "%s is missing; uv would resolve fresh releases" % posix(config),
        )
        with config.open("rb") as handle:
            exclude_newer = tomllib.load(handle).get("exclude-newer")
        self.assertIsNotNone(exclude_newer, "uv.toml does not set exclude-newer")
        days = duration_days(str(exclude_newer))
        self.assertIsNotNone(
            days, "uv.toml exclude-newer %r is not a duration" % (exclude_newer,)
        )
        self.assertGreaterEqual(days, COOLDOWN_DAYS)

    def test_every_uv_lock_inherits_the_repository_window(self):
        locks = list(walk_manifests("uv.lock"))
        if not locks:
            self.skipTest("no vendored uv.lock remains")
        for lock in locks:
            with self.subTest(lock=posix(lock)):
                self.assertEqual(
                    uv_config_for(lock),
                    ROOT / "uv.toml",
                    "%s is governed by another uv config, not the repository "
                    "exclude-newer" % posix(lock),
                )


if __name__ == "__main__":
    unittest.main()
