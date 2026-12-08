#!/usr/bin/env python3
"""Live registry/search-path isolation guard for the test-only Nixtest runner.

The `flake-layout-baseline` check evaluates the personal Darwin host and writes
its selector/alias inventory to `$inventory` (lowercase env name). This test
reads that inventory and fails when the exact test-only `nixtest` input is
registered or published as a search-path alias. Representative unrelated
aliases must remain so the exclusion is proven to be name-specific. Without a
live inventory (evaluator-only fixtures, non-Darwin systems) the live test
skips cleanly.
"""

import json
import os
import pathlib
import unittest

EXCLUDED_NAME = "nixtest"
REQUIRED_REGISTRY_ALIASES = ("home-manager", "nixpkgs", "self")
REQUIRED_SEARCH_ALIASES = tuple("nix/path/%s" % name for name in REQUIRED_REGISTRY_ALIASES)


def load_inventory(environ=None):
    environ = os.environ if environ is None else environ
    raw = environ.get("INVENTORY") or environ.get("inventory")
    if not raw:
        return None
    path = pathlib.Path(raw)
    if not path.is_file():
        return None
    try:
        inventory = json.loads(path.read_text())
    except (OSError, ValueError):
        return None
    return inventory if isinstance(inventory, dict) else None


def wiring_aliases(inventory):
    if not isinstance(inventory, dict):
        return None
    wiring = inventory.get("hostWiring")
    if not isinstance(wiring, dict):
        return None
    registry = wiring.get("registryAliases")
    search = wiring.get("searchPathAliases")
    if not isinstance(registry, list) or not isinstance(search, list):
        return None
    return registry, search


def isolation_violations(inventory):
    aliases = wiring_aliases(inventory)
    if aliases is None:
        return None
    registry, search = aliases
    failures = []
    if EXCLUDED_NAME in registry:
        failures.append("hostWiring.registryAliases.%s" % EXCLUDED_NAME)
    for alias in search:
        if not isinstance(alias, str):
            failures.append("hostWiring.searchPathAliases (non-string entry)")
        elif alias == EXCLUDED_NAME or alias.endswith("/" + EXCLUDED_NAME):
            failures.append("hostWiring.searchPathAliases.%s" % alias)
    for name in REQUIRED_REGISTRY_ALIASES:
        if name not in registry:
            failures.append("hostWiring.registryAliases.%s (missing unrelated alias)" % name)
    for alias in REQUIRED_SEARCH_ALIASES:
        if alias not in search:
            failures.append("hostWiring.searchPathAliases.%s (missing unrelated alias)" % alias)
    return failures


class LiveInventoryTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.inventory = load_inventory()

    def test_live_registry_and_search_path_exclude_nixtest(self):
        if self.inventory is None:
            self.skipTest("no live inventory available (set $inventory)")
        failures = isolation_violations(self.inventory)
        if failures is None:
            self.skipTest("inventory has no hostWiring (non-Darwin or evaluator-only)")
        self.assertEqual(failures, [])


class GuardTests(unittest.TestCase):
    def inventory_with(self, registry, search):
        return {"hostWiring": {"registryAliases": registry, "searchPathAliases": search}}

    def guard_failures(self, inventory):
        failures = isolation_violations(inventory)
        assert failures is not None
        return failures

    def test_guard_accepts_unrelated_aliases_and_nixtest_prefix_siblings(self):
        self.assertEqual(
            self.guard_failures(
                self.inventory_with(
                    ["home-manager", "nixpkgs", "nixtest-other", "self"],
                    ["nix/path/home-manager", "nix/path/nixpkgs", "nix/path/self"],
                )
            ),
            [],
        )

    def test_guard_rejects_a_registered_nixtest_input(self):
        self.assertIn(
            "hostWiring.registryAliases.nixtest",
            self.guard_failures(
                self.inventory_with(
                    ["home-manager", "nixpkgs", "nixtest", "self"],
                    ["nix/path/home-manager", "nix/path/nixpkgs", "nix/path/self"],
                )
            ),
        )

    def test_guard_rejects_a_published_nixtest_search_path(self):
        self.assertIn(
            "hostWiring.searchPathAliases.nix/path/nixtest",
            self.guard_failures(
                self.inventory_with(
                    ["home-manager", "nixpkgs", "self"],
                    [
                        "nix/path/home-manager",
                        "nix/path/nixpkgs",
                        "nix/path/nixtest",
                        "nix/path/self",
                    ],
                )
            ),
        )

    def test_guard_skips_without_host_wiring(self):
        self.assertIsNone(isolation_violations({"selectors": {}}))
        self.assertIsNone(isolation_violations(None))


if __name__ == "__main__":
    unittest.main()
