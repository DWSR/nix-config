# Local package-provenance fixture: evaluates the moved Prisma/proxy overlay in
# the area's own pin context and asserts the pinned Prisma engines, generated
# client, stable proxy, and guest (unstable) proxy shape. Linux-only because
# the overlay's engines target Linux; evaluation does not download or build an
# engine.
{ lib, pkgs }:
let
  fail = message: throw "litellm-package-provenance: ${message}";

  engines = pkgs.litellm-prisma-engines;
  cli = pkgs.litellm-prisma-cli;
  client = pkgs.litellm-prisma-client;
  stable = pkgs.litellm-db;
  unstable = pkgs.litellm-db-unstable;

  checks = {
    enginePin =
      engines.version == "5.17.0"
      && engines.passthru.engineCommit == "393aa359c9ad4a4bb28630fb5613f9c281cde053"
      &&
        engines.meta.platforms == [
          "aarch64-linux"
          "x86_64-linux"
        ];
    cliPin =
      cli.version == "5.17.0"
      && cli.passthru.engines == engines
      && cli.passthru.engineCommit == engines.passthru.engineCommit;
    clientName = client.pname == "litellm-prisma-client";

    stableProxy =
      (stable.pname or "") == "litellm"
      && stable.passthru.prismaVersion == "5.17.0"
      && stable.passthru.prismaClient == client
      && lib.hasSuffix "/litellm/proxy/schema.prisma" stable.passthru.schemaPath;
    unstableProxy =
      (unstable.pname or "") == "litellm"
      && unstable.version == pkgs.unstable.python3Packages.litellm.version
      && unstable.passthru.prismaVersion == "5.17.0"
      && unstable.passthru.prismaClient.pname == "litellm-prisma-client";
  };

  failed = lib.filter (name: checks.${name} != true) (lib.attrNames checks);
in
if failed != [ ] then
  fail "failed checks: ${lib.concatStringsSep ", " failed}"
else
  {
    inherit checks;
    report = checks;
  }
