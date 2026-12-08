# Recursive source walk for the fabro sandbox flake-input prewarm (issue
# #374). Walks the whole input graph, not just the root's direct inputs, so
# transitive inputs that are not followed into one of the root's inputs are
# included too (fenix's rust-analyzer-src, nix-snapshotter's globset,
# homebrew's brew-src, ...). The fabro guest roots this closure in its store
# (flakes/fabro-vm/sandbox.nix) so sandbox containers, which bind-mount
# the guest `/nix/store`, resolve `nix flake metadata` / `nix flake check
# --no-build` inputs offline instead of re-fetching the pinned archives from
# GitHub.
#
# The walk preserves input attribute names so it can skip the exact test-only
# `nixtest` input and its whole child graph at any depth (the root edge and
# the Home Base follows child both use that name). Only the exact name is
# skipped: a sibling such as `nixtest-other` and every unrelated input source
# stay in the prewarm.
#
# `inputs` is the flake's root `inputs` attrset (minus `self`). `rootOutPath`
# is the root flake's own source path (`self.outPath`). Local inputs -- the
# `flakes/<area>` relative path inputs the repository layout adds -- are
# traversed so their external dependencies are still collected, but their own
# source paths are not: they are the checkout (or a subtree of it), and
# rooting the checkout in the guest store would prewarm the working tree
# instead of a cached external dependency closure.
#
# A node is local when its `outPath` equals `rootOutPath` or is nested under
# `rootOutPath + "/"`. The separator keeps an external input whose store path
# merely shares the checkout's name prefix (`...-source-other`) in the
# prewarm. External inputs are fetched source trees and never live under the
# root's own source path.
#
# This is an outPath-prefix detection and therefore assumes stock Nix
# relative-input semantics: a local input is copied into the store under the
# root source it belongs to. An engine that copies local inputs to unrelated
# store paths would not be recognized by the prefix test and could root the
# checkout in the guest store. If such an engine is adopted, extend `isLocal`
# with a source-identity fallback (for example, a `sourceInfo` without a
# `rev`) rather than relying on the prefix alone. Do not add that fallback
# speculatively: external `path:`/tarball inputs also lack a `rev` and would
# be misclassified as local.
#
# Kept as a standalone function so tests/sandbox/pin.test.js can exercise the
# walk against a fixture graph without evaluating the repository flake (which
# would fetch every locked source inside the test build); root supplies its
# own `inputs` and `self.outPath` binding.
{ inputs, rootOutPath }:
let
  inherit (builtins)
    attrNames
    concatMap
    elem
    foldl'
    stringLength
    substring
    ;

  isLocal =
    node:
    let
      outPath = node.outPath or null;
    in
    outPath != null
    && (
      outPath == rootOutPath || substring 0 (stringLength rootOutPath + 1) outPath == "${rootOutPath}/"
    );

  isTestOnlyInput = name: name == "nixtest";

  walk =
    name: flake:
    if isTestOnlyInput name then
      [ ]
    else
      let
        outPath = flake.outPath or null;
        children = flake.inputs or { };
      in
      (if outPath == null || isLocal flake then [ ] else [ outPath ])
      ++ concatMap (child: walk child children.${child}) (attrNames children);

  all = concatMap (name: walk name inputs.${name}) (attrNames inputs);
in
# Only collected external source paths are deduplicated; local nodes never
# enter the list.
foldl' (seen: path: if elem path seen then seen else seen ++ [ path ]) [ ] all
