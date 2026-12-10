# Root-owned Nixtest case registry data (spec nixtest-root-contracts, task 1).
# Family tasks extend `cases` and `companions` here; root output wiring and the
# registration conformance driver both read this single declaration.
let
  registration = {
    owner = "root";
    suite = "root/registration";
    identityCase = "root registration case declares the owner, suite, and case identity";
    case = "root registration evaluator probe reports the fixed rejection diagnostic";
    companion = "nixtest-eval-root-registration";
    rejection = "nixtest root registration diagnostic: the unrelated host contract was rejected";
  };
in
{
  inherit registration;

  cases = {
    registration = {
      selector = registration.suite;
      modules = [ ./registration.nix ];
      args = {
        inherit (registration)
          owner
          identityCase
          case
          companion
          rejection
          ;
        selector = registration.suite;
        controlFixture = ./fixtures/control.nix;
      };
      observations = [
        {
          inherit (registration) suite case;
          actual = {
            status = 1;
            signal = null;
            diagnostic = registration.rejection;
          };
        }
      ];
    };
  };

  companions = {
    registration = {
      program = registration.companion;
      inherit (registration) suite case;
      fixture = ./fixtures/diagnostic.nix;
      controlFixture = ./fixtures/control.nix;
      expectedControl = {
        inherit (registration)
          owner
          suite
          case
          companion
          rejection
          ;
      };
      required = [ registration.rejection ];
      forbidden = [
        "darwin-rebuild"
        "nixos-rebuild"
        "switch-to-configuration"
      ];
    };
  };
}
