# Root-owned Fly source-input contract Nixtest case (spec
# nixtest-root-contracts, task 2.16; Requirements 1.1-1.4, 2.1, 2.4,
# 3.1-3.3, 4.1, 4.2, 4.4, 5.1-5.4).
#
# The subject is the consumer fixture lock and the root nixpkgs input. The
# fixture delegates nixpkgs resolution to the root lock instead of carrying a
# duplicate pin. The offline supplied-input success/failure behavior stays in
# the native Linux runtime lane (`checks.aarch64-linux.fly-app-deploy` and the
# `fly-shell` CI lane); this check never evaluates a deployment script, starts
# a loopback server, builds a package, or reads a secret value.
{
  src,
  nixpkgsRev,
  nixpkgsNarHash,
  ...
}:
let
  fixtureLock = builtins.fromJSON (builtins.readFile (src + "/tests/fly-app/fixture/flake.lock"));
  rootLock = builtins.fromJSON (builtins.readFile (src + "/flake.lock"));
  fixtureRoot = fixtureLock.nodes.${fixtureLock.root or "root"};
  fixtureCapture = fixtureLock.nodes.${fixtureRoot.inputs.repoSource}.locked.path;
  # Node labels are traversal-order artifacts; resolve the root's direct
  # `nixpkgs` input instead of assuming it owns the plain label.
  rootPin = rootLock.nodes.${rootLock.nodes.root.inputs.nixpkgs}.locked;
in
{
  suites."root/fly-source".tests = [
    {
      name = "the fixture lock delegates nixpkgs to the root lock";
      type = "assertions";
      assertions = {
        "the fixture lock captures the full source tree" = fixtureCapture == "../../..";

        "the fixture lock does not pin nixpkgs" = !(fixtureLock.nodes ? nixpkgs);

        "the lock files match the root input the check evaluates with" =
          rootPin.rev == nixpkgsRev && rootPin.narHash == nixpkgsNarHash;
      };
    }
  ];
}
