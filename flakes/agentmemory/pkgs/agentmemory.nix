{ inputs }:
final: _prev: {
  agentmemory =
    inputs.agentmemory.packages.${final.stdenv.hostPlatform.system}.agentmemory.overrideAttrs
      (old: {
        patches = (old.patches or [ ]) ++ [
          ../patches/bm25-index-cap.patch
          ../patches/disable-otel.patch
        ];
        postPatch = (old.postPatch or "") + ''
          cp ${./agentmemory-deps/package.json} package.json
          cp ${./agentmemory-deps/package-lock.json} package-lock.json
        '';
        npmDeps = final.importNpmLock { npmRoot = ./agentmemory-deps; };
        npmConfigHook = final.importNpmLock.npmConfigHook;
        nativeBuildInputs =
          builtins.filter (input: (input.name or "") != "npm-config-hook") (old.nativeBuildInputs or [ ])
          ++ [ final.importNpmLock.npmConfigHook ];
        passthru = (old.passthru or { }) // {
          sourceRevision = "03b171b1424fd48940265308e89dcfd1d005ea3f";
          iiiVersion = "0.19.7";
          iiiRevision = "iii/v0.19.7";
        };
      });

  agentmemory-tools = final.callPackage ../scripts/agentmemory-tools/package.nix { };
}
