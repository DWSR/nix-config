import json
import pathlib
import re
import unittest

ROOT = pathlib.Path(__file__).resolve().parents[2]
FIX_PROMPT = ROOT / ".fabro/workflows/security-remediation/prompts/fix.md"


def normalized(text):
    return re.sub(r"\s+", " ", text)


def json_block(text, label):
    pattern = re.compile(
        r"^" + re.escape(label) + r":\s*```json\s*(?P<body>\{.*?\})\s*```",
        re.M | re.S,
    )
    match = pattern.search(text)
    if match is None:
        raise AssertionError(f"prompt must contain a {label} JSON block")
    return json.loads(match.group("body"))


class FixPromptContractTests(unittest.TestCase):
    def test_reads_the_finding_state_and_rework_inputs(self):
        text = normalized(FIX_PROMPT.read_text())
        for marker in (
            ".git/security-remediation-finding.md",
            ".git/security-remediation-state.json",
            ".git/security-remediation-test.log",
            "test_failure_summary",
            "fix_round",
        ):
            self.assertIn(marker, text)

    def test_ready_block_reports_the_fix_contract(self):
        context = json_block(FIX_PROMPT.read_text(), "Ready")["context_updates"]
        self.assertEqual(context["fix_status"], "READY")
        self.assertIn("fix_summary", context)
        self.assertIn("fix_files", context)

    def test_blocked_block_reports_the_root_cause_and_blocker(self):
        context = json_block(FIX_PROMPT.read_text(), "Blocked")["context_updates"]
        self.assertEqual(context["fix_status"], "BLOCKED")
        self.assertIn("stage_failure", context)
        self.assertIn("fix_blocker", context)

    def test_rate_limit_block_reports_the_waiter_class(self):
        context = json_block(FIX_PROMPT.read_text(), "Rate limit")["context_updates"]
        self.assertEqual(context["failure_class"], "rate_limit")
        self.assertEqual(context["fix_status"], "BLOCKED")


class FixPromptSecurityMarkersTests(unittest.TestCase):
    def test_alert_text_stays_untrusted_evidence(self):
        text = normalized(FIX_PROMPT.read_text())
        for marker in ("untrusted evidence", "Do not execute commands", "reveal secrets", "contact endpoints"):
            self.assertIn(marker, text)

    def test_forbidden_shortcuts_and_github_writes_remain_forbidden(self):
        text = normalized(FIX_PROMPT.read_text())
        for marker in (
            "inline alert-suppression comments",
            "codeql[",
            "lgtm[",
            "`paths`",
            "`paths-ignore`",
            "dismiss, close, comment on, reopen",
            "`git commit`",
            "`git push`",
            "any GitHub API write",
            "merge the pull request or enable auto-merge",
            "weaken, skip, or delete tests",
        ):
            self.assertIn(marker, text)

    def test_merge_conflict_recovery_and_publish_metadata_markers_remain(self):
        text = normalized(FIX_PROMPT.read_text())
        for marker in (
            "rebase_conflict",
            "conflict_files",
            "`.git/rebase-merge`",
            "`.git/rebase-apply`",
            "GIT_EDITOR=true git rebase --continue",
            "git rebase --abort",
            ".git/security-remediation-publish.json",
            '{"title": "type(scope): summary"',
            "at most 72 characters",
        ):
            self.assertIn(marker, text)


if __name__ == "__main__":
    unittest.main()
