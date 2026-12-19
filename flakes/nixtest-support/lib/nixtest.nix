{
  pkgs,
  nixtest,
  lib ? pkgs.lib,
}:
let
  nixtestLib = nixtest.lib { inherit pkgs lib; };

  nameDigest = selector: builtins.substring 0 16 (builtins.hashString "sha256" selector);

  isName = value: builtins.isString value && value != "";

  firstIndex =
    predicate: values:
    let
      indices = lib.range 0 (builtins.length values - 1);
      matches = builtins.filter (index: predicate (builtins.elemAt values index)) indices;
    in
    if matches == [ ] then null else builtins.head matches;

  duplicateNames =
    names:
    let
      unique = lib.unique names;
    in
    builtins.filter (name: (lib.count (candidate: candidate == name) names) > 1) unique;

  validateCases =
    selector: suiteName: tests:
    let
      fail = message: throw "nixtest contract '${selector}': ${message}";
      caseNames = map (test: test.name or null) tests;
      duplicateCaseNames = duplicateNames (builtins.filter isName caseNames);
      invalidIndex = firstIndex (caseName: !(isName caseName)) caseNames;
      checks = lib.imap0 (
        index: test:
        let
          caseName = builtins.elemAt caseNames index;
          type = test.type or null;
        in
        if !(isName caseName) then
          fail "suite '${suiteName}' has a case at index ${toString index} with a missing or empty name"
        else if type != "unit" && type != "assertions" then
          fail "case '${caseName}' in suite '${suiteName}' uses unsupported type ${builtins.toJSON type}; only unit and assertions are allowed"
        else if test ? actualDrv then
          fail "case '${caseName}' in suite '${suiteName}' declares actualDrv, which is out of contract"
        else if test ? script then
          fail "case '${caseName}' in suite '${suiteName}' declares script, which is out of contract"
        else if type == "unit" && !(test ? expected) then
          fail "case '${caseName}' in suite '${suiteName}' is a unit test without expected"
        else if type == "unit" && !(test ? actual) then
          fail "case '${caseName}' in suite '${suiteName}' is a unit test without actual"
        else if type == "assertions" && !(test ? assertions) then
          fail "case '${caseName}' in suite '${suiteName}' is an assertions test without assertions"
        else
          true
      ) tests;
    in
    if invalidIndex != null then
      fail "suite '${suiteName}' has a case at index ${toString invalidIndex} with a missing or empty name"
    else if duplicateCaseNames != [ ] then
      fail "duplicate case '${builtins.head duplicateCaseNames}' in suite '${suiteName}'"
    else
      builtins.deepSeq checks true;

  validateSuites =
    selector: suites:
    let
      fail = message: throw "nixtest contract '${selector}': ${message}";
      suiteNames = map (suite: suite.name or null) suites;
      duplicateSuiteNames = duplicateNames (builtins.filter isName suiteNames);
      invalidIndex = firstIndex (suiteName: !(isName suiteName)) suiteNames;
      checks = lib.imap0 (
        index: suite:
        let
          suiteName = builtins.elemAt suiteNames index;
          tests = suite.tests or [ ];
        in
        if !(isName suiteName) then
          fail "suite at index ${toString index} has a missing or empty name"
        else if tests == [ ] then
          fail "empty selection: suite '${suiteName}' has no runnable cases"
        else
          validateCases selector suiteName tests
      ) suites;
    in
    if suites == [ ] then
      fail "empty selection: no suites were selected"
    else if invalidIndex != null then
      fail "suite at index ${toString invalidIndex} has a missing or empty name"
    else if duplicateSuiteNames != [ ] then
      fail "duplicate suite '${builtins.head duplicateSuiteNames}'"
    else
      builtins.deepSeq checks suites;

  validate =
    {
      selector,
      suites,
      skip,
    }:
    if skip != "" then
      throw "nixtest contract '${selector}': skip is not supported (got ${builtins.toJSON skip})"
    else
      validateSuites selector suites;

  mkManifest =
    {
      selector,
      modules,
      args ? { },
    }:
    let
      evaluated =
        builtins.addErrorContext "nixtest contract '${selector}': evaluation of the selected modules failed"
          (nixtestLib.mkNixtestConfig { inherit modules args; });
      suites = validate {
        inherit selector;
        suites = evaluated.finalConfig;
        skip = evaluated.skip or "";
      };
    in
    builtins.addErrorContext "nixtest contract '${selector}': validation of the selected cases failed" (
      builtins.deepSeq suites {
        finalConfig = suites;
        json = builtins.toJSON suites;
      }
    );

  mkRunner =
    { selector }:
    let
      digest = nameDigest selector;
      cli = pkgs.callPackage "${nixtest.sourceInfo.outPath}/package.nix" { };
    in
    pkgs.writeShellScript "nixtest-runner-${digest}" ''
      if ${lib.escapeShellArg "${cli}/bin/nixtest"} --tests "$1" --no-color; then
        exit 0
      else
        status=$?
        printf 'nixtest contract %s failed (exit %s)\n' ${lib.escapeShellArg "'${selector}'"} "$status" >&2
        exit "$status"
      fi
    '';

  mkContractCheck =
    {
      selector,
      modules,
      args ? { },
      observations ? null,
    }:
    let
      digest = nameDigest selector;
      manifest = mkManifest { inherit selector modules args; };
      manifestFile = pkgs.writeText "nixtest-manifest-${digest}.json" manifest.json;
      runner = mkRunner { inherit selector; };
      companion = pkgs.callPackage ../package.nix { };
    in
    if observations == null then
      pkgs.runCommand "nixtest-contract-${digest}" { } ''
        ${runner} ${manifestFile}
        touch $out
      ''
    else
      let
        # `observations` accepts a JSON list or attrset (serialized literally),
        # a string file path, a path value, or a derivation/path-like attrset
        # with `outPath` (e.g. `"${app}/observations.json"` or `app.outPath`).
        # Path and derivation inputs select the observations file; only plain
        # data values are serialized as JSON.
        observationsFile =
          if builtins.isString observations then
            observations
          else if builtins.isPath observations then
            "${observations}"
          else if builtins.isAttrs observations && observations ? outPath then
            "${observations.outPath}"
          else
            pkgs.writeText "nixtest-observations-${digest}.json" (builtins.toJSON observations);
      in
      pkgs.runCommand "nixtest-contract-${digest}" { } ''
        work=$(mktemp -d)
        ${companion}/bin/nixtest-companion observe \
          --manifest ${manifestFile} \
          --observations ${lib.escapeShellArg observationsFile} \
          --output "$work/manifest.json"
        ${runner} "$work/manifest.json"
        touch $out
      '';
in
{
  inherit mkContractCheck mkManifest mkRunner;
}
