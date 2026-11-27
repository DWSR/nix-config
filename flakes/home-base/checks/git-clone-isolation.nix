{
  system,
  nixpkgs,
  home-manager,
}:
let
  pkgs = import nixpkgs { inherit system; };
  gitCacheClone = pkgs.callPackage ../scripts/git-clone-isolation.nix { };

  renderModule =
    extra:
    let
      homeManager = home-manager.lib.homeManagerConfiguration {
        inherit pkgs;
        modules = [
          ../modules/git-clone-isolation.nix
          (_: {
            home.username = "git-clone-isolation-test";
            home.homeDirectory = "/home/git-clone-isolation-test";
            home.stateVersion = "25.11";
          })
          extra
        ];
      };
      inherit (homeManager) config;
      packageNames = map (pkg: pkg.name or pkg.pname or "") config.home.packages;
      gci = config.programs.git-clone-isolation;
    in
    {
      inherit (gci) cacheRoot cloneRoot defaultBranch;
      enabled = gci.enable;
      packageInHomePackages = builtins.elem "git-cache-clone" packageNames;
      expectedCacheRoot = "${config.xdg.stateHome}/git-clone-isolation";
      expectedCloneRoot = "${config.home.homeDirectory}/scratch";
    };

  hmRender = {
    enabled = renderModule { programs.git-clone-isolation.enable = true; };
    disabled = renderModule { programs.git-clone-isolation.enable = false; };
  };

  packageCheck = pkgs.runCommand "git-cache-clone-package" { } ''
    export HOME=$(mktemp -d)
    export XDG_CACHE_HOME="$HOME/.cache"
    export XDG_CONFIG_HOME="$HOME/.config"
    export XDG_DATA_HOME="$HOME/.local/share"
    export XDG_STATE_HOME="$HOME/.local/state"

    ${gitCacheClone}/bin/git-cache-clone --help > help.txt
    test -s help.txt

    ${gitCacheClone}/bin/git-cache-clone --version > version.txt
    read -r version < version.txt
    test "$version" = "git-cache-clone 0.1.0"

    PATH="${gitCacheClone}/bin:$PATH" ${pkgs.git}/bin/git cache-clone --version > git-version.txt
    read -r git_version < git-version.txt
    test "$git_version" = "git-cache-clone 0.1.0"

    test ! -e "$XDG_STATE_HOME/git-clone-isolation"
    touch $out
  '';

  suite =
    pkgs.runCommand "git-cache-clone"
      {
        nativeBuildInputs = [
          pkgs.git
          pkgs.git-lfs
          pkgs.nodejs
        ];
        GIT_CACHE_CLONE_BIN = "${gitCacheClone}/bin/git-cache-clone";
        GIT_CLONE_ISOLATION_HM_RENDER = builtins.toJSON hmRender;
      }
      ''
        export HOME=$(mktemp -d)
        export XDG_CACHE_HOME="$HOME/.cache"
        export XDG_CONFIG_HOME="$HOME/.config"
        export XDG_DATA_HOME="$HOME/.local/share"
        export XDG_STATE_HOME="$HOME/.local/state"

        cp -R ${../.} source
        chmod -R u+w source
        cd source

        node --test tests/git-clone-isolation/
        touch $out
      '';
in
{
  inherit gitCacheClone;

  checks = {
    git-cache-clone = suite;
    git-clone-isolation = suite;
    git-cache-clone-package = packageCheck;
    git-clone-isolation-package = packageCheck;
  };
}
