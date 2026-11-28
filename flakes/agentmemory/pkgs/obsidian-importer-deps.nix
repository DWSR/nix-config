final: _prev: {
  # js-yaml for the managed Obsidian-to-AgentMemory importer. Keep its
  # vendored Node dependency tree independent of other SQLite consumers.
  obsidian-importer-deps = final.buildNpmPackage {
    pname = "obsidian-importer-deps";
    version = "0.0.1";
    nodejs = final.nodejs_22;

    src = ./obsidian-importer-deps;

    npmDeps = final.importNpmLock { npmRoot = ./obsidian-importer-deps; };
    inherit
      (final.callPackage (final.path + "/pkgs/build-support/node/import-npm-lock/hooks") {
        nodejs = final.nodejs_22;
      })
      npmConfigHook
      ;
    dontNpmBuild = true;

    # The default `buildNpmPackage` install phase assumes the package
    # ships a `bin` field and copies the project under
    # `$out/lib/node_modules/<pname>/`. We just want a flat
    # `node_modules` tree the importer script can `require()` from,
    # so we override the install phase and copy the resolved
    # `node_modules/` contents straight into `$out/lib/node_modules/`.
    installPhase = ''
      runHook preInstall
      mkdir -p $out/lib/node_modules
      cp -R node_modules/. $out/lib/node_modules/
      runHook postInstall
    '';

    meta = with final.lib; {
      description = "Vendored js-yaml for the Obsidian-to-AgentMemory importer";
      platforms = platforms.darwin ++ platforms.linux;
    };
  };
}
