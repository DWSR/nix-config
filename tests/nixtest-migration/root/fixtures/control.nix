# Fixed valid control fixture for the registration companion app. The app
# evaluates this file to prove the evaluator boundary works, then compares the
# machine-readable identity with the registry declaration.
{
  owner = "root";
  suite = "root/registration";
  case = "root registration evaluator probe reports the fixed rejection diagnostic";
  companion = "nixtest-eval-root-registration";
  rejection = "nixtest root registration diagnostic: the unrelated host contract was rejected";
}
