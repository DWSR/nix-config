# Root-owned registration seed case (spec nixtest-root-contracts, task 1;
# Requirements 2.1-2.4, 4.1-4.3, 5.1, 5.2). The registry supplies the declared
# owner/case identity and the fixed control fixture; this module asserts they
# agree and declares the evaluator diagnostic slot that the root companion app
# fills. It never evaluates a host configuration or reads a secret.
{
  owner,
  selector,
  identityCase,
  case,
  companion,
  rejection,
  controlFixture,
  ...
}:
let
  control = import controlFixture;
in
{
  suites."root/registration".tests = [
    {
      name = identityCase;
      type = "unit";
      expected = {
        inherit (control)
          owner
          suite
          case
          companion
          ;
      };
      actual = {
        inherit owner case companion;
        suite = selector;
      };
    }
    {
      name = case;
      type = "unit";
      expected = {
        status = 1;
        signal = null;
        diagnostic = rejection;
      };
      actual = null;
    }
  ];
}
