{
  pkgs,
  homeManager,
  ...
}:
let
  renderModule =
    extra:
    let
      configuration = homeManager.lib.homeManagerConfiguration {
        inherit pkgs;
        modules = [
          ../../modules/git-clone-isolation.nix
          (_: {
            home.username = "git-clone-isolation-test";
            home.homeDirectory = "/home/git-clone-isolation-test";
            home.stateVersion = "25.11";
          })
          extra
        ];
      };
      inherit (configuration) config;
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

  enabled = renderModule {
    programs.git-clone-isolation.enable = true;
  };

  disabled = renderModule {
    programs.git-clone-isolation.enable = false;
  };
in
{
  suites."home-base/git-clone-isolation".tests = [
    {
      name = "enabled Home Manager module installs the git-cache-clone wrapper and default paths";
      type = "unit";
      expected = {
        enabled = true;
        packageInHomePackages = true;
        cacheRoot = enabled.expectedCacheRoot;
        cloneRoot = enabled.expectedCloneRoot;
        defaultBranch = "main";
      };
      actual = {
        inherit (enabled)
          enabled
          packageInHomePackages
          cacheRoot
          cloneRoot
          defaultBranch
          ;
      };
    }
    {
      name = "disabled Home Manager module omits git-clone-isolation wrapper package";
      type = "unit";
      expected = {
        enabled = false;
        packageInHomePackages = false;
      };
      actual = {
        inherit (disabled) enabled packageInHomePackages;
      };
    }
  ];
}
