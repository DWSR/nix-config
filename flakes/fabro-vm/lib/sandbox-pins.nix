# Pure lock-graph resolution for the pinned sandbox image builder input
# (nix-built-container-for-default-fabro-environmen spec, task 7.1; design
# "Repository Checks → Implementation Notes"; requirements 2.2, 2.3, 6.1,
# 6.2).
#
# The sandbox image is only reproducible if its build inputs are pinned. The
# `nix-snapshotter` flake input is the image builder, so this resolves the
# lock's `root.inputs.nix-snapshotter` edge and reports whether the node
# carries both a locked `rev` and a locked `narHash`. A missing root edge, a
# dangling edge, or an unpinned (path / git-without-lock) node produces a
# named `error` instead of letting an unpinned image build.
#
# The input is resolved from the lock graph edge, not from a hard-coded node
# label: re-locking can suffix every node label (`nix-snapshotter_2`, ...),
# and the edge is what the flake actually consumes. The edge is either a
# direct node label (string) or a `follows` path (a list of input names
# rooted at the lock root); both forms resolve to a node.
#
# The pure result is shared by the root `fabro-sandbox-pinned` derivation
# (scripts/fabro-sandbox-pinned.nix), the area pin fixture, and the real
# guest report so every caller interprets the same graph.
{ lockFile }:
let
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

  error =
    if edge == null then
      "fabro-sandbox-pinned: flake.lock has no ${edgeLabel} edge; the pinned sandbox image input is missing."
    else if nodeName == null then
      "fabro-sandbox-pinned: flake.lock ${edgeLabel} edge is dangling (${builtins.toJSON edge}); the sandbox image input does not resolve to a lock node."
    else if rev == null || narHash == null then
      "fabro-sandbox-pinned: the node '${nodeName}' resolved from flake.lock ${edgeLabel} is unpinned (missing locked.rev and/or locked.narHash); the sandbox image would not be reproducible."
    else
      null;
in
{
  inherit
    edge
    edgeLabel
    inputName
    narHash
    nodeName
    rev
    error
    ;
}
