# Pinned-input check for the sandbox image (nix-built-container-for-default-
# fabro-environmen spec, task 7.1; design "Repository Checks → Implementation
# Notes"; requirements 2.2, 2.3, 6.1, 6.2).
#
# The sandbox image is only reproducible if its build inputs are pinned. The
# `nix-snapshotter` flake input is the image builder, so this check reads
# `flake.lock` and fails evaluation unless the node the input resolves to
# carries both a locked `rev` and a locked `narHash`. A missing root edge, a
# dangling edge, or an unpinned (path / git-without-lock) node aborts with a
# named message rather than letting an unpinned image build.
#
# The input is resolved from the lock graph edge (`root.inputs.nix-snapshotter`),
# not from a hard-coded node label: re-locking can suffix every node label
# (`nix-snapshotter_2`, ...), and the edge is what the flake actually consumes.
# The edge is either a direct node label (string) or a `follows` path (a list
# of input names rooted at the lock root); both forms resolve to a node.
#
# `lockFile` is a parameter (defaulting to this repository's `flake.lock`) so
# the same function can be evaluated against fixture locks; see
# tests/fabro-sandbox/pinned.test.js.
{
  pkgs,
  lockFile ? ../flake.lock,
}:
let
  inherit (pkgs) lib;

  inputName = "nix-snapshotter";
  edgeLabel = "root.inputs.${inputName}";

  lock = builtins.fromJSON (builtins.readFile lockFile);
  nodes = lock.nodes or { };

  # Lock format 7 writes the root as a node label (`"root": "root"` with a
  # `nodes.root` entry); earlier locks inline the root attrset. Accept both.
  root =
    if builtins.isAttrs (lock.root or null) then
      lock.root
    else if builtins.isString (lock.root or null) then
      nodes.${lock.root} or { }
    else
      { };

  edge = (root.inputs or { }).${inputName} or null;

  # Resolve a `follows` path (rooted at the lock root) to a node label. Each
  # segment selects an input on the current node; a segment can itself be a
  # follows path, so resolve that first.
  resolvePath =
    path:
    let
      step =
        current: names:
        if names == [ ] then
          null
        else
          let
            name = builtins.head names;
            rest = builtins.tail names;
            next = (current.inputs or { }).${name} or null;
            resolved =
              if builtins.isString next then
                (if builtins.hasAttr next nodes then next else null)
              else if builtins.isList next then
                resolvePath next
              else
                null;
          in
          if resolved == null then
            null
          else if rest == [ ] then
            resolved
          else
            step nodes.${resolved} rest;
    in
    step root path;

  nodeName =
    if builtins.isString edge then
      (if builtins.hasAttr edge nodes then edge else null)
    else if builtins.isList edge then
      resolvePath edge
    else
      null;

  node = if nodeName == null then null else nodes.${nodeName};
  locked = if node == null then null else node.locked or null;
  rev = if locked == null then null else locked.rev or null;
  narHash = if locked == null then null else locked.narHash or null;
in
assert lib.assertMsg (edge != null)
  "fabro-sandbox-pinned: flake.lock has no ${edgeLabel} edge; the pinned sandbox image input is missing.";
assert lib.assertMsg (nodeName != null)
  "fabro-sandbox-pinned: flake.lock ${edgeLabel} edge is dangling (${builtins.toJSON edge}); the sandbox image input does not resolve to a lock node.";
assert lib.assertMsg (rev != null && narHash != null)
  "fabro-sandbox-pinned: the node '${nodeName}' resolved from flake.lock ${edgeLabel} is unpinned (missing locked.rev and/or locked.narHash); the sandbox image would not be reproducible.";
pkgs.runCommand "fabro-sandbox-pinned"
  {
    inherit rev narHash;
    passthru = {
      node = nodeName;
    };
  }
  ''
    printf 'nix-snapshotter pinned from %s: node=%s rev=%s narHash=%s\n' '${edgeLabel}' '${nodeName}' "$rev" "$narHash" > "$out"
  ''
