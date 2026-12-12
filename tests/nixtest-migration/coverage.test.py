#!/usr/bin/env python3
"""Validate the owner coverage ledgers against the in-repository CI routing.

Every ledger maps baseline JS/TS Nix-contract cases to replacement Nixtest
selectors. This suite keeps that mapping honest and offline:

- each ledger parses and every row carries a known state;
- a `ported` row carries its replacement check and evidence, and does not
  record a blocker (``blocked``/``not built``/``failed``) in its own evidence;
- when a ledger declares the reconciled ``ci`` list, every ported row's
  replacement check is linked to an entry, and that selector exists in the
  real inventory (``.github/ci-root-checks.json`` selectors or the
  ``AREA_CHECKS`` block of ``.github/workflows/ci.yml``);
- declared systems are supported by the owner manifest;
- a ledger that declares ``outcomes`` accounts for every ``ported`` row
  exactly once as a positive control, an intended negative, or a
  success-with-warning, so rejections and warnings stay distinct from ordinary
  passes (retained rows keep their runtime disposition instead).

The ``ci`` list is required for the ledgers named in ``RECONCILED_RECORDS``.
A record whose replacement selector was retired with its subject (the removed
guest VMs) declares ``retirement`` instead, keeping the rows and naming no
live selector. Later cutover tasks extend that tuple as they reconcile their
owners; the final audit task requires it for every owner.
"""

import glob
import json
import pathlib
import re
import unittest

HERE = pathlib.Path(__file__).resolve().parent
REPO = HERE.parents[1]
AREA_LEDGERS = sorted(glob.glob(str(REPO / "flakes" / "*" / "tests" / "nixtest" / "coverage.json")))
ROOT_LEDGERS = sorted(glob.glob(str(HERE / "coverage" / "*.json")))
ROOT_CHECKS = REPO / ".github" / "ci-root-checks.json"
CI_WORKFLOW = REPO / ".github" / "workflows" / "ci.yml"
SUPPORTED_SYSTEMS = ("aarch64-darwin", "x86_64-darwin", "aarch64-linux")
STATES = frozenset(("ported", "retained", "blocked", "excluded", "out-of-scope"))
# Reconciled by nixtest-ci-cutover task 2.1; extended by 2.2-2.7 and finally
# required for every owner by task 4.
RECONCILED_RECORDS = (
    "flakes/agentmemory/tests/nixtest/coverage.json",
    "flakes/builders/tests/nixtest/coverage.json",
    "flakes/fabro/tests/nixtest/coverage.json",
    "flakes/fabro-vm/tests/nixtest/coverage.json",
    "flakes/home-base/tests/nixtest/coverage.json",
    "flakes/macos-desktop/tests/nixtest/coverage.json",
    "flakes/mcp/tests/nixtest/coverage.json",
    "flakes/opencode/tests/nixtest/coverage.json",
    "flakes/pi/tests/nixtest/coverage.json",
    "tests/nixtest-migration/coverage/root-agentmemory-matrix.json",
    "tests/nixtest-migration/coverage/root-ast-grep.json",
    "tests/nixtest-migration/coverage/root-fabro-darwin.json",
    "tests/nixtest-migration/coverage/root-fly-source.json",
    "tests/nixtest-migration/coverage/root-gh-stack.json",
    "tests/nixtest-migration/coverage/root-git-mcp-signing.json",
    "tests/nixtest-migration/coverage/root-git-mcp-source.json",
    "tests/nixtest-migration/coverage/root-grep-app.json",
    "tests/nixtest-migration/coverage/root-lima.json",
    "tests/nixtest-migration/coverage/root-litellm-catalog.json",
    "tests/nixtest-migration/coverage/root-litellm-service.json",
    "tests/nixtest-migration/coverage/root-linux-builder.json",
    "tests/nixtest-migration/coverage/root-linux-builder-pin.json",
    "tests/nixtest-migration/coverage/root-mac-builder.json",
    "tests/nixtest-migration/coverage/root-personal-tailscale.json",
    "tests/nixtest-migration/coverage/root-pi.json",
    "tests/nixtest-migration/coverage/root-rtk.json",
)
# The linux-builder, mac-builder, and fabro-vm guest VMs were removed from the
# repository after these root owners were reconciled, retiring their checks. The
# rows keep the retired-check provenance and the record names the retirement
# instead of `ci`/`platforms`, which would name a selector that no longer exists.
RETIRED_RECORDS = (
    "tests/nixtest-migration/coverage/root-fabro-darwin.json",
    "tests/nixtest-migration/coverage/root-litellm-service.json",
    "tests/nixtest-migration/coverage/root-linux-builder.json",
    "tests/nixtest-migration/coverage/root-linux-builder-pin.json",
    "tests/nixtest-migration/coverage/root-mac-builder.json",
)
# Integration records carry a single reviewed state instead of per-case rows;
# they are audited for presence but have no rows, `ci`, or `platforms` block.
STATE_ONLY_RECORDS = (
    "tests/nixtest-migration/coverage/root-selectors.json",
)
AUDITED_RECORDS = RECONCILED_RECORDS + STATE_ONLY_RECORDS
# A row-level blocker is evidence about the replacement check itself. Platform
# keys (`aarch64-…`, `x86_64-…`) record what happened on other runners and
# `negativeCase` names the intended rejection, so both stay out of the scan.
PLATFORM_EVIDENCE_KEY = re.compile(r"^(aarch64|x86_64)-")
EVIDENCE_BLOCKERS = re.compile(r"\b(blocked|not built|failed)\b", re.IGNORECASE)
EXPECTED_REJECTION = re.compile(
    r"reject|abort|diagnostic|status 1|forbidden|expected|intended", re.IGNORECASE)
# A value that already records a pass is evidence for the row, even when it
# also names the negative control that failed as intended.
RECORDED_PASS = re.compile(r"\bpass(ed)?\b", re.IGNORECASE)
# A value describing a temporary mutation and its restore is the row's own
# negative-control note, not a blocker for the replacement.
CONTROLLED_NEGATIVE = re.compile(r"mutation|temporar|restored", re.IGNORECASE)


def load(path):
    return json.loads(pathlib.Path(path).read_text())


def workflow_area_checks(text):
    """Return ``{area: {system: [check]}}`` from the workflow ``AREA_CHECKS``."""
    match = re.search(r"(?m)^      AREA_CHECKS: \|\n((?:        .*\n|\n)+)", text)
    if match is None:
        raise AssertionError("ci.yml has no AREA_CHECKS block")
    body = "\n".join(line[8:] for line in match.group(1).splitlines() if line.strip())
    return json.loads(body)


def relative(path):
    return pathlib.Path(path).resolve().relative_to(REPO).as_posix()


class CoverageLedgerTests(unittest.TestCase):
    def setUp(self):
        self.ledgers = {relative(path): (path, load(path))
                        for path in AREA_LEDGERS + ROOT_LEDGERS}
        self.root_selectors = set(load(ROOT_CHECKS)["selectors"])
        self.area_checks = workflow_area_checks(CI_WORKFLOW.read_text())

    def area_manifest_systems(self, owner):
        manifest = REPO / "flakes" / owner / "area.json"
        return json.loads(manifest.read_text())["systems"] if manifest.is_file() else []

    def known_selectors(self, path, owner):
        if path.startswith("flakes/"):
            return {check for checks in self.area_checks.get(owner, {}).values()
                    for check in checks}
        return set(self.root_selectors)

    def test_every_ledger_parses_with_owner_and_rows(self):
        self.assertTrue(self.ledgers, "no coverage ledgers found")
        for path, (_, record) in self.ledgers.items():
            with self.subTest(path=path):
                self.assertIsInstance(record, dict)
                self.assertIsInstance(record.get("owner"), str)
                self.assertTrue(record["owner"])
                # Integration records (for example root-selectors.json) carry a
                # state instead of per-case rows.
                self.assertTrue(
                    isinstance(record.get("rows"), list) or record.get("state"),
                    "ledger has neither rows nor a state")

    def test_rows_carry_a_known_state_and_a_baseline_case(self):
        for path, (_, record) in self.ledgers.items():
            for row in record.get("rows", []):
                with self.subTest(path=path, row=row.get("baselineCase")):
                    self.assertIn(row.get("state"), STATES)
                    if path.startswith("tests/"):
                        continue
                    case = row.get("baselineCase")
                    self.assertIsInstance(case, dict)
                    self.assertIn("file", case)
                    self.assertIn("test", case)

    def test_ported_rows_carry_a_replacement_and_evidence(self):
        for path, (_, record) in self.ledgers.items():
            for row in record.get("rows", []):
                if row.get("state") != "ported":
                    continue
                with self.subTest(path=path, row=row.get("baselineCase")):
                    replacement = row.get("replacement")
                    self.assertIsInstance(replacement, dict)
                    self.assertTrue(replacement.get("check"))
                    self.assertTrue(replacement.get("case"))
                    evidence = row.get("evidence")
                    self.assertIsInstance(evidence, dict)
                    self.assertTrue(evidence)

    def test_ported_rows_do_not_record_a_blocker(self):
        for path, (_, record) in self.ledgers.items():
            for row in record.get("rows", []):
                if row.get("state") != "ported":
                    continue
                evidence = row.get("evidence") or {}
                for key, value in evidence.items():
                    if (not isinstance(value, str) or key == "negativeCase"
                            or PLATFORM_EVIDENCE_KEY.match(key)
                            or CONTROLLED_NEGATIVE.search(value)):
                        continue
                    # Judge each value on its own so a pass note cannot mask a
                    # blocker in another field. Only the matched clause word is
                    # removed, so "passed on darwin; not built on linux" still
                    # fails while "the intended rejection" does not.
                    clause = EXPECTED_REJECTION.sub("", value)
                    clause = RECORDED_PASS.sub("", clause)
                    with self.subTest(path=path, key=key,
                                      row=row.get("baselineCase")):
                        self.assertIsNone(EVIDENCE_BLOCKERS.search(clause),
                                          f"{key}: {value}")

    def test_ported_systems_are_declared_and_supported(self):
        for path, (_, record) in self.ledgers.items():
            owner = record.get("owner")
            declared = self.area_manifest_systems(owner)
            for row in record.get("rows", []):
                if row.get("state") != "ported":
                    continue
                for system in row.get("systems") or []:
                    with self.subTest(path=path, system=system):
                        self.assertIn(system, SUPPORTED_SYSTEMS)
                        if declared:
                            self.assertIn(system, declared)

    @staticmethod
    def retirement(record):
        """Return the retirement evidence for a record whose check was removed."""
        return record.get("retirement") or {}

    def test_reconciled_ledgers_link_every_ported_row_to_a_live_selector(self):
        for path in RECONCILED_RECORDS:
            with self.subTest(path=path):
                self.assertIn(path, self.ledgers, "reconciled ledger is missing")
                _, record = self.ledgers[path]
                if self.retirement(record):
                    continue
                declared = {entry["selector"] for entry in record.get("ci") or []}
                linked = {row["replacement"]["check"]
                          for row in record.get("rows", []) if row.get("state") == "ported"}
                self.assertTrue(declared, "reconciled ledger has no ci entries")
                self.assertEqual(linked - declared, set(),
                                 "ported rows without a ci entry")

    def test_reconciled_platforms_record_a_status_and_an_exclusion_detail(self):
        for path in RECONCILED_RECORDS:
            _, record = self.ledgers[path]
            if self.retirement(record):
                continue
            owner = record["owner"]
            declared = self.area_manifest_systems(owner)
            platforms = record.get("platforms")
            with self.subTest(path=path):
                self.assertIsInstance(platforms, dict)
                self.assertTrue(platforms)
            for system, entry in (platforms or {}).items():
                with self.subTest(path=path, system=system):
                    self.assertIn(system, SUPPORTED_SYSTEMS)
                    if declared:
                        self.assertIn(system, declared)
                    self.assertTrue(entry.get("status"))
                    if entry["status"] != "selected":
                        self.assertTrue(entry.get("command"),
                                        "excluded/blocked system needs its command")
                        self.assertTrue(entry.get("routing") or entry.get("note"))

    def test_ci_entries_name_a_real_inventory_selector_and_supported_systems(self):
        for path in RECONCILED_RECORDS:
            _, record = self.ledgers[path]
            owner = record["owner"]
            known = self.known_selectors(path, owner)
            declared = self.area_manifest_systems(owner)
            for entry in record.get("ci") or []:
                selector = entry.get("selector")
                with self.subTest(path=path, selector=selector):
                    self.assertIn(selector, known)
                    self.assertTrue(entry.get("inventory"))
                    self.assertTrue(entry.get("job"))
                    self.assertTrue(entry.get("routing"))
                    self.assertTrue(entry.get("observed"))
                    systems = entry.get("systems") or []
                    self.assertTrue(systems)
                    for system in systems:
                        self.assertIn(system, SUPPORTED_SYSTEMS)
                        if declared:
                            self.assertIn(system, declared)

    @staticmethod
    def row_outcome_name(row):
        """Name a row by its baseline test, plus the subcase when it repeats.

        Root ledgers record the subcase beside ``baselineCase``; a ledger may
        also nest it inside ``baselineCase``. Read both so a repeated test name
        always stays distinct.
        """
        case = row.get("baselineCase") or {}
        name = case.get("test")
        subcase = (case.get("baselineSubcase") or case.get("subcase")
                   or row.get("baselineSubcase") or row.get("subcase"))
        return f"{name}: {subcase}" if subcase else name

    def test_declared_outcomes_account_for_every_ported_row(self):
        keys = {"positiveControl", "intendedNegative", "successWithWarning"}
        for path, (_, record) in self.ledgers.items():
            outcomes = record.get("outcomes")
            if outcomes is None:
                if path in RECONCILED_RECORDS and path.startswith("tests/"):
                    self.fail(f"{path}: reconciled root ledger has no outcomes")
                continue
            with self.subTest(path=path):
                self.assertEqual(set(outcomes), keys)
                self.assertIsInstance(outcomes["positiveControl"], int)
                # Retained rows keep their runtime disposition instead of a
                # replacement outcome, so the three buckets account for the rows
                # that make a replacement claim (`ported`).
                names = [self.row_outcome_name(row)
                         for row in record.get("rows", [])
                         if row.get("state") == "ported"]
                listed = outcomes["intendedNegative"] + outcomes["successWithWarning"]
                self.assertTrue(all(isinstance(name, str) and name for name in listed))
                self.assertEqual(len(set(listed)), len(listed),
                                 "a row is listed twice")
                self.assertEqual(set(listed) - set(names), set(),
                                 "outcome names unknown rows")
                self.assertEqual(outcomes["positiveControl"] + len(listed), len(names),
                                 "outcomes do not account for every ported row")

    def test_every_ledger_is_audited_and_totals_reconcile(self):
        """The final inventory: one audited record per ledger, every row counted."""
        self.assertEqual(sorted(self.ledgers), sorted(AUDITED_RECORDS))
        for path, (_, record) in self.ledgers.items():
            rows = record.get("rows")
            with self.subTest(path=path):
                if rows is None:
                    self.assertIn(path, STATE_ONLY_RECORDS)
                    self.assertTrue(record.get("state"))
                    continue
                states = [row.get("state") for row in rows]
                self.assertEqual(set(states) - STATES, set())
                counts = {state: states.count(state) for state in STATES}
                self.assertEqual(sum(counts.values()), len(rows),
                                 "every row carries exactly one state")
                # A reconciled row-bearing record names its routing and its
                # per-platform status, so a pass cannot hide a blocked lane.
                if not self.retirement(record):
                    self.assertTrue(record.get("ci"), "missing ci routing")
                    self.assertTrue(record.get("platforms"),
                                    "missing platform status")
                outcomes = record.get("outcomes")
                if outcomes is not None:
                    listed = (len(outcomes["intendedNegative"])
                              + len(outcomes["successWithWarning"]))
                    self.assertEqual(outcomes["positiveControl"] + listed,
                                     counts["ported"],
                                     "outcomes do not total the ported rows")

    def test_retired_records_name_a_retired_selector_and_no_live_routing(self):
        # The guest VMs are gone, so the records keep their rows as provenance
        # and name the retirement instead of a selector the inventory lacks.
        retired = {path for path, (_, record) in self.ledgers.items()
                   if self.retirement(record)}
        self.assertEqual(retired, set(RETIRED_RECORDS))
        for path in RETIRED_RECORDS:
            _, record = self.ledgers[path]
            evidence = self.retirement(record)
            with self.subTest(path=path):
                self.assertRegex(evidence.get("removedBy") or "",
                                 r"^[0-9a-f]{7,40}$")
                self.assertTrue(evidence.get("reason"))
                self.assertEqual(evidence.get("check"), record.get("check"))
                self.assertNotIn(record.get("check"), self.root_selectors)
                self.assertNotIn("ci", record, "a retired record names live routing")
                self.assertNotIn("platforms", record,
                                 "a retired record names live routing")

    def test_the_removed_omlx_owner_has_no_directory_and_no_rows(self):
        # oMLX was deleted from the repository; the mcp ledger records that as a
        # removed owner instead of keeping or inventing rows for it.
        path = "flakes/mcp/tests/nixtest/coverage.json"
        _, record = self.ledgers[path]
        removed = {entry.get("owner"): entry
                   for entry in record.get("removedOwners") or []}
        self.assertIn("omlx", removed)
        self.assertRegex(removed["omlx"].get("removedBy") or "", r"^[0-9a-f]{7,40}$")
        self.assertFalse((REPO / "flakes" / "omlx").exists())
        self.assertEqual(
            [row for row in record.get("rows", [])
             if "flakes/omlx/" in json.dumps(row) or row.get("owner") == "omlx"],
            [])


if __name__ == "__main__":
    unittest.main()
