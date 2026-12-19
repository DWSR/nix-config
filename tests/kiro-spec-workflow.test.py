import pathlib
import unittest

ROOT = pathlib.Path(__file__).resolve().parents[1]
PROMPTS = ROOT / ".fabro/workflows/kiro-spec/prompts"
RULE = ROOT / ".kiro/settings/rules/secret-material-handling.md"


class KiroSpecSecretMaterialTests(unittest.TestCase):
    def prompt(self, name):
        return " ".join((PROMPTS / name).read_text().split())

    def test_spec_prompts_reference_the_secret_material_rule(self):
        for name in ("requirements.md", "design.md", "tasks.md"):
            with self.subTest(prompt=name):
                self.assertIn(
                    ".kiro/settings/rules/secret-material-handling.md",
                    self.prompt(name),
                )

    def test_design_and_tasks_prompts_keep_operator_provisioning_markers(self):
        for name in ("design.md", "tasks.md"):
            with self.subTest(prompt=name):
                self.assertIn("## Operator Provisioning", self.prompt(name))

    def test_rule_exists_for_the_spec_prompts_to_reference(self):
        self.assertTrue(RULE.is_file())
        self.assertIn("## Operator Provisioning", RULE.read_text())


if __name__ == "__main__":
    unittest.main()
