# Root compatibility composition shared by the flake outputs and host modules.
#
# Root composes area exports through this module instead of raw `//` so that
# name discovery stays lazy (builtins.attrNames must not force a derivation or
# an unrelated thunk), duplicate selectors fail with every claiming origin, and
# published compatibility aliases are re-exported by name only. The registry
# helper reserves the `area-*` input namespace before the first relative area
# edge lands: a registry entry for only an area's store subtree loses the
# enclosing source tree.
let
  inherit (builtins)
    attrNames
    concatMap
    concatStringsSep
    filter
    foldl'
    groupBy
    hasAttr
    isAttrs
    length
    listToAttrs
    map
    substring
    ;

  isFlake = value: isAttrs value && (value._type or null) == "flake";

  taggedNames =
    origins:
    concatMap (origin: map (name: { inherit name origin; }) (attrNames origins.${origin})) (
      attrNames origins
    );

  nameClaims = origins: groupBy (claim: claim.name) (taggedNames origins);

  duplicateNames =
    origins:
    let
      claims = nameClaims origins;
    in
    filter (name: length claims.${name} > 1) (attrNames claims);

  duplicateMessage =
    origins:
    let
      claims = nameClaims origins;
    in
    "flake/compat.nix: duplicate selector names across origins:\n"
    + concatStringsSep "\n" (
      map (name: "  - ${name}: ${concatStringsSep ", " (map (claim: claim.origin) claims.${name})}") (
        duplicateNames origins
      )
    );

  missingNames = expected: source: filter (name: !(hasAttr name source)) expected;

  throwMissing = message: missing: throw "${message}: ${concatStringsSep ", " missing}";

  # Merge named origin sets without forcing values. Names are checked for
  # duplicate claims before the sets are combined, so a fixture value that
  # throws is never touched by name discovery.
  merge =
    origins:
    let
      duplicates = duplicateNames origins;
    in
    if duplicates != [ ] then
      throw (duplicateMessage origins)
    else
      foldl' (merged: origin: merged // origins.${origin}) { } (attrNames origins);

  # Merge origins and fail when a promised selector is absent. `expected` is a
  # list of selector names; the check reads names only.
  compose =
    {
      origins,
      expected ? [ ],
    }:
    let
      merged = merge origins;
      missing = missingNames expected merged;
    in
    if missing != [ ] then
      throwMissing "flake/compat.nix: missing required selector(s)" missing
    else
      merged;

  # Compose the root check set: the legacy/incumbent block is always origin
  # `legacy`, while area exports keep their own origin names. The duplicate
  # contract matches `compose`. A missing published selector is not an
  # `expected` failure here; `flake-layout-baseline` compares the root's
  # selector inventory with the committed baseline instead.
  composeRoot =
    {
      legacy,
      origins,
      expected ? [ ],
    }:
    if hasAttr "legacy" origins then
      throw "flake/compat.nix: composeRoot reserves the `legacy` origin name"
    else
      compose {
        origins = origins // {
          inherit legacy;
        };
        inherit expected;
      };

  # Re-export only the selected names from a source set. This keeps published
  # compatibility aliases explicit instead of exposing every new area output.
  reExport =
    {
      origin ? "root",
      names,
      source,
    }:
    let
      missing = missingNames names source;
    in
    if missing != [ ] then
      throwMissing "flake/compat.nix: ${origin} is missing published selector(s)" missing
    else
      listToAttrs (
        map (name: {
          inherit name;
          value = source.${name};
        }) names
      );

  # Area flakes are composed by root, not registered per host. Keep every
  # incumbent flake input name registered and withhold the reserved namespace.
  isAreaInput = name: substring 0 5 name == "area-";

  # Test-only and root-composition-only inputs are withheld from host
  # registry/search-path aliases. Only those exact names are skipped; a sibling
  # input whose name merely shares a prefix (for example `nixtest-other`) stays
  # registered.
  isTestOnlyInput = name: name == "nixtest" || name == "flake-parts";

  registryInputs =
    inputs:
    let
      registered = filter (
        name: !(isAreaInput name) && !(isTestOnlyInput name) && isFlake inputs.${name}
      ) (attrNames inputs);
    in
    listToAttrs (
      map (name: {
        inherit name;
        value = inputs.${name};
      }) registered
    );
in
{
  inherit
    compose
    composeRoot
    isAreaInput
    merge
    reExport
    registryInputs
    ;
}
