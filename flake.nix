{
  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/nixpkgs-26.11";
    nixpkgs-unstable.url = "github:nixos/nixpkgs/nixpkgs-unstable";

    direnv-instant = {
      url = "github:Mic92/direnv-instant";
      inputs.nixpkgs.follows = "nixpkgs";
    };

    # Package-only source for the personal host's stock Nix engine (spec
    # flake-repository-layout, Requirement 1). The pinned platform sets do
    # not carry `nixVersions.nix_2_36`, so this immutable nixpkgs revision is
    # imported only to select that exact package in
    # configurations/personal/default.nix. `flake = false` keeps it out of
    # the common-darwin registry (`lib.isType "flake"` filter) and the
    # generated `/etc/nix/path` aliases.
    nix-stock = {
      url = "github:NixOS/nixpkgs/630d015caca0160317b7ec234497983429359f04";
      flake = false;
    };

    # Fly area (spec flake-repository-layout, task 9): the reusable app
    # module, image helpers, Linux deployment runtime, and module/image
    # checks live in `flakes/fly/`. Root re-exports the public selectors and
    # composes the area's checks; `flake/compat.nix` withholds `area-*`
    # inputs from the host registry because a registry entry for only the
    # area's store subtree loses its enclosing source tree.
    area-fly = {
      url = "path:./flakes/fly";
      inputs.nixpkgs.follows = "nixpkgs";
      inputs.nix-snapshotter.follows = "nix-snapshotter";
      inputs.sops-nix.follows = "sops-nix";
    };

    # Shared packages area (spec flake-repository-layout, task 13): the stable
    # and unstable constructors, fixed-package overrides, and Tailscale pin
    # live in `flakes/packages/`. Root re-exports the same overlay functions
    # through `overlays/default.nix`; both external pins follow the root so
    # the standalone and composed package contexts stay identical.
    area-packages = {
      url = "path:./flakes/packages";
      inputs.nixpkgs.follows = "nixpkgs";
      inputs.nixpkgs-unstable.follows = "nixpkgs-unstable";
    };

    # Test-only Nixtest runner source (spec nixtest-foundation, task 1.1):
    # the immutable upstream flake at the committed revision. `dir=lib`
    # selects the runner library while the same checkout root still supplies
    # `package.nix` for the CLI. This pin is kept exact (no nixpkgs follows)
    # so the recorded source identity is reproducible; Home Base follows it
    # in composition and `nix-config flake-scope` compares the full identity.
    nixtest.url = "gitlab:TECHNOFAB/nixtest/c4ab29d7964ac1fabca4960aad12fe8c71242077?dir=lib";

    # Shared shell/terminal Home Manager area (spec flake-repository-layout,
    # task 14): reusable zsh, starship, atuin, SSH, Git/GH/hook, Zellij, and
    # Tailscale Serve modules plus the Zellij plug-in overlay live in
    # `flakes/home-base/`. The common HM profile imports the named modules
    # from here and `overlays/default.nix` delegates the plug-in overlay, so
    # the host keeps its existing enablement and package identities. Shared
    # external pins follow the root; the plug-in overlay and module fixture
    # consume the packages area.
    area-home-base = {
      url = "path:./flakes/home-base";
      inputs.nixpkgs.follows = "nixpkgs";
      inputs.nixpkgs-unstable.follows = "nixpkgs-unstable";
      inputs.home-manager.follows = "home-manager";
      inputs.fenix.follows = "fenix";
      inputs.packages.follows = "area-packages";
      inputs.nixtest.follows = "nixtest";
      inputs.nixtest-support.follows = "area-nixtest-support";
    };

    # Nixvim area (spec flake-repository-layout, task 16): the reusable
    # editor configuration, its Lua tier fixtures, and the shadowenv-vim
    # editor package live in `flakes/nixvim/`. Root imports the named HM
    # module with the host package set, delegates the overlay through
    # `custom-packages`, and keeps the production host checks. The shared
    # pin follows the root so the standalone and composed package contexts
    # stay identical.
    area-nixvim = {
      url = "path:./flakes/nixvim";
      inputs.nixpkgs.follows = "nixpkgs";
      inputs.nixpkgs-unstable.follows = "nixpkgs-unstable";
      inputs.nixvim.follows = "nixvim";
      inputs.stylix.follows = "stylix";
      inputs.home-manager.follows = "home-manager";
      inputs.nixneovimplugins.follows = "nixneovimplugins";
      inputs.packages.follows = "area-packages";
    };

    # macOS desktop area (spec flake-repository-layout, task 20): Hammerspoon
    # packaging/annotations, the `home.hammerspoon` and `home.deskflow`
    # modules, and their host-free renderers live in
    # `flakes/macos-desktop/`. Root imports the named HM modules, delegates the
    # package overlay through `custom-packages`, and keeps the real-host
    # wiring/semantic selectors. The shared pin follows the root so standalone
    # and composed package contexts stay identical.
    area-macos-desktop = {
      url = "path:./flakes/macos-desktop";
      inputs.nixpkgs.follows = "nixpkgs";
      inputs.home-manager.follows = "home-manager";
      inputs.nixtest.follows = "nixtest";
      inputs.nixtest-support.follows = "area-nixtest-support";
    };

    # SQLite backup area (spec flake-repository-layout, task 22): the
    # Litestream overlay, `home.sqliteBackup` Home Manager module, operator
    # CLI, and Darwin rclone verifier live in `flakes/sqlite-backup/`. Root
    # imports the named modules, delegates the overlay through
    # `custom-packages`, and keeps the real backup selection in the personal
    # profile. The shared pins follow the root so the standalone and composed
    # package contexts stay identical.
    area-sqlite-backup = {
      url = "path:./flakes/sqlite-backup";
      inputs.nixpkgs.follows = "nixpkgs";
      inputs.nixpkgs-unstable.follows = "nixpkgs-unstable";
      inputs.home-manager.follows = "home-manager";
      inputs.packages.follows = "area-packages";
    };

    # MCP area (spec flake-repository-layout, tasks 24-25): the MCP server
    # package definitions, vendored npm/Go sources, reusable `home.mcp` and
    # SOPS bridge modules, signing/operator scripts, and offline fixtures
    # live in `flakes/mcp/`. Root delegates the package overlay through
    # `custom-packages`, imports the modules with the personal host package
    # set, and keeps the real-host checks. Every external pin follows the
    # root so standing alone and composed package contexts stay identical.
    area-mcp = {
      url = "path:./flakes/mcp";
      inputs.nixpkgs.follows = "nixpkgs";
      inputs.nixpkgs-unstable.follows = "nixpkgs-unstable";
      inputs.home-manager.follows = "home-manager";
      inputs.nix-darwin.follows = "darwin";
      inputs.sops-nix.follows = "sops-nix";
      inputs.packages.follows = "area-packages";
      inputs.nixtest.follows = "nixtest";
      inputs.nixtest-support.follows = "area-nixtest-support";
    };

    # Agents area: the agent-facing prose this repo installs — global and
    # per-host instruction chunks, subagent prompts, output styles, skills,
    # and the vendored model system prompts — lives in `flakes/agents/` in
    # plain AGENTS.md / SKILL.md formats. The area runs its checks on Linux
    # only; its `lib` exports are system-independent, so Darwin hosts (Pi)
    # read them without a Darwin check row.
    area-agents = {
      url = "path:./flakes/agents";
      inputs.nixpkgs.follows = "nixpkgs";
    };

    # SDD area (spec flake-repository-layout, task 26): the kiro-spec CLI,
    # cc-sdd scaffolder/skills, bootstrap helper, and Home Manager modules
    # live in `flakes/sdd/`; its instruction and agent-prompt assets now live
    # in the agents area. Root delegates the
    # package overlay through `custom-packages`, imports the named modules,
    # and keeps the whole-repo corpus and real host/image wiring checks.
    # Every external pin follows the root so standalone and composed package
    # contexts stay identical.
    area-sdd = {
      url = "path:./flakes/sdd";
      inputs.nixpkgs.follows = "nixpkgs";
      inputs.nixpkgs-unstable.follows = "nixpkgs-unstable";
      inputs.packages.follows = "area-packages";
    };

    # AgentMemory area (task 27): root delegates the overlay and module, keeps
    # the real host matrix, and shares the upstream `agentmemory` source pin.
    area-agentmemory = {
      url = "path:./flakes/agentmemory";
      inputs.nixpkgs.follows = "nixpkgs";
      inputs.nixpkgs-unstable.follows = "nixpkgs-unstable";
      inputs.home-manager.follows = "home-manager";
      inputs.packages.follows = "area-packages";
      inputs.agentmemory.follows = "agentmemory";
      inputs.nixtest.follows = "nixtest";
      inputs.nixtest-support.follows = "area-nixtest-support";
    };

    # Pi area (task 28): active `programs.pi.coding-agent` wrapper, assets,
    # extension, and RPIV packages. Root imports the module with the real
    # AgentMemory/cc-sdd interfaces and keeps the host-matrix assertions.
    area-pi = {
      url = "path:./flakes/pi";
      inputs.nixpkgs.follows = "nixpkgs";
      inputs.nixpkgs-unstable.follows = "nixpkgs-unstable";
      inputs.home-manager.follows = "home-manager";
      inputs.pi.follows = "pi";
      inputs.packages.follows = "area-packages";
      inputs.agents.follows = "area-agents";
      inputs.nono.follows = "area-nono";
      inputs.nixtest.follows = "nixtest";
      inputs.nixtest-support.follows = "area-nixtest-support";
    };

    # Builders area (task 29): portable Lima launcher modules and their
    # standalone render fixtures. Root keeps the personal-host proofs and
    # passes the Fabro mount tags from the host declaration.
    area-builders = {
      url = "path:./flakes/builders";
      inputs.nixpkgs.follows = "nixpkgs";
      inputs.nixpkgs-unstable.follows = "nixpkgs-unstable";
      inputs.home-manager.follows = "home-manager";
      inputs.packages.follows = "area-packages";
      inputs.nixtest.follows = "nixtest";
      inputs.nixtest-support.follows = "area-nixtest-support";
    };

    area-audiomxd-governor = {
      url = "path:./flakes/audiomxd-governor";
      inputs.nixpkgs.follows = "nixpkgs";
    };

    # Rex area: the terminal multiplexer's packaged CLI, its macOS app
    # bundle, the generated agent skill stub, and the wrapped Home Manager
    # module live in `flakes/rex/`. Root composes the area with the vendor
    # pin below; the personal host imports the area module instead of the
    # vendor flake.
    area-rex = {
      url = "path:./flakes/rex";
      inputs.nixpkgs.follows = "nixpkgs";
      inputs.rex.follows = "rex";
    };

    # nono area: the capability-based sandbox package and reusable tool
    # profiles live in `flakes/nono/`. Root composes the area with the shared
    # nixpkgs pin; consumers read `inputs.area-nono.profiles.<system>` or
    # `inputs.area-nono.lib.profileModels`.
    area-nono = {
      url = "path:./flakes/nono";
      inputs.nixpkgs.follows = "nixpkgs";
    };

    # Nixtest support area: the shared evaluator harness, observation
    # collector, and contract adapter live in `flakes/nixtest-support/`. Each
    # contract area takes it as a local input so the public can evaluate a
    # single area flake without the root repository; it carries no deployed
    # output and is withheld from the host registry with the other areas.
    area-nixtest-support = {
      url = "path:./flakes/nixtest-support";
      inputs.nixpkgs.follows = "nixpkgs";
    };

    # LiteLLM area (spec flake-repository-layout, task 32): the catalog,
    # NixOS gateway and database modules, Home Manager agent, affinity
    # bridge, Prisma overlay, and schema/views live in `flakes/litellm/`.
    # Root imports the modules, passes the catalog projections to the guest
    # Fabro module, and keeps the real PostgreSQL/ordering proofs
    # and published selectors. Every external pin follows the root so the
    # standalone and composed package contexts stay identical.
    area-litellm = {
      url = "path:./flakes/litellm";
      inputs.nixpkgs.follows = "nixpkgs";
      inputs.nixpkgs-unstable.follows = "nixpkgs-unstable";
      inputs.home-manager.follows = "home-manager";
      inputs.packages.follows = "area-packages";
    };

    # Fabro area (spec flake-repository-layout, task 33): the pinned upstream
    # CLI overlay, `programs.fabro` Home Manager module, sync/reconcile
    # operator tools, and the vendored workflow skill live in
    # `flakes/fabro/`. Root delegates the overlay and module, uses the area
    # package for the sync app, and keeps its own `.fabro/` workflow
    # validation. Every external pin follows the root so standalone and
    # composed package contexts stay identical.
    area-fabro = {
      url = "path:./flakes/fabro";
      inputs.nixpkgs.follows = "nixpkgs";
      inputs.nixpkgs-unstable.follows = "nixpkgs-unstable";
      inputs.home-manager.follows = "home-manager";
      inputs.packages.follows = "area-packages";
      inputs.nixtest.follows = "nixtest";
      inputs.nixtest-support.follows = "area-nixtest-support";
    };

    # Fabro VM guest area (spec flake-repository-layout, task 44): the guest
    # `iii` engine/worker catalog overlay, Fabro service, shared Postgres
    # module, API bridge, and iii console/software-factory modules live in
    # `flakes/fabro-vm/`. Root delegates the overlay and imports the named
    # modules with the guest package set; the area also exports the reusable
    # boot/image wiring (`nixosModules.boot`/`image`), the sandbox modules
    # (`nixosModules.sandbox`/`sandbox-image`), and their scripts, artifact
    # constructors, pin resolution, and fixtures. Every external pin follows
    # the root so standalone and composed package contexts stay identical.
    area-fabro-vm = {
      url = "path:./flakes/fabro-vm";
      inputs.nixpkgs.follows = "nixpkgs";
      inputs.nixpkgs-unstable.follows = "nixpkgs-unstable";
      inputs.packages.follows = "area-packages";
      inputs.nixtest.follows = "nixtest";
      inputs.nixtest-support.follows = "area-nixtest-support";
    };

    # Sandbox image builder for the fabro Lima VM guest
    # (configurations/fabro-vm): the pinned pdtpartners/nix-snapshotter,
    # consumed through its `overlays.default` so the guest's
    # `pkgs.nix-snapshotter.buildImage` resolves to the input's correctly
    # wired builder. nixpkgs ships its own `nix-snapshotter`, but its
    # `passthru.buildImage` callPackage does not thread the `globset`
    # dependency through, so it fails to evaluate. Its nixpkgs input
    # follows the flake's so no second nixpkgs is fetched.
    nix-snapshotter = {
      url = "github:pdtpartners/nix-snapshotter";
      inputs.nixpkgs.follows = "nixpkgs";
    };
    op-shell-plugins = {
      url = "github:1Password/shell-plugins";
      inputs.nixpkgs.follows = "nixpkgs";
    };
    nixneovimplugins = {
      url = "github:NixNeovim/NixNeovimPlugins";
      inputs.nixpkgs.follows = "nixpkgs";
    };

    fenix = {
      url = "github:nix-community/fenix/02f06fe6040dc6b54603cb2fbb0eba6313248683";
      inputs.nixpkgs.follows = "nixpkgs";
    };

    nix-index-database = {
      url = "github:nix-community/nix-index-database";
      inputs.nixpkgs.follows = "nixpkgs";
    };

    nixvim = {
      url = "github:nix-community/nixvim/nixos-26.11";
      inputs.nixpkgs.follows = "nixpkgs";
    };

    stylix = {
      url = "github:nix-community/stylix/release-26.11";
      inputs.nixpkgs.follows = "nixpkgs";
    };

    darwin = {
      url = "github:LnL7/nix-darwin/nix-darwin-26.11";
      inputs.nixpkgs.follows = "nixpkgs";
    };

    home-manager = {
      url = "github:nix-community/home-manager/release-26.11";
      inputs.nixpkgs.follows = "nixpkgs";
    };

    homebrew = {
      url = "github:zhaofengli/nix-homebrew";
    };

    homebrew-core = {
      url = "github:homebrew/homebrew-core";
      flake = false;
    };

    homebrew-cask = {
      url = "github:homebrew/homebrew-cask";
      flake = false;
    };

    homebrew-bundle = {
      url = "github:homebrew/homebrew-bundle";
      flake = false;
    };

    homebrew-deskflow = {
      url = "github:deskflow/homebrew-tap";
      flake = false;
    };

    homebrew-unf = {
      url = "github:cyrusradfar/homebrew-unf";
      flake = false;
    };

    homebrew-whatcable = {
      url = "github:darrylmorley/homebrew-whatcable";
      flake = false;
    };

    git-issue-tracker = {
      url = "github:nnunley/git-issue-tracker";
      flake = false;
    };

    git-hooks = {
      url = "github:cachix/git-hooks.nix";
      inputs.nixpkgs.follows = "nixpkgs";
    };

    treefmt-nix = {
      url = "github:numtide/treefmt-nix";
      inputs.nixpkgs.follows = "nixpkgs";
    };

    sops-nix = {
      url = "github:Mic92/sops-nix";
      inputs.nixpkgs.follows = "nixpkgs";
    };

    # Source checkout of nixpkgs 25.05, used only to source rsync 3.4.x
    # for the fabro guest (configurations/fabro-vm/default.nix pins it in
    # an overlay): nixpkgs' rsync 3.5.0 breaks the kernel build's
    # post-install source copy inside the nix sandbox
    # (RsyncProject/rsync#1050-class local-copy regression). flake =
    # false so the overlay can `import` the tree like a checkout; the
    # branch tip is pinned by flake.lock.
    rsync34 = {
      url = "github:NixOS/nixpkgs/nixos-26.11";
      flake = false;
    };

    # Official Pi coding-agent flake (`packages.<system>.pi`), pinned to the
    # release tag the repo ships. The area's `modules/coding-agent.nix` owns
    # the Home Manager wrapper, so no third-party Nix packaging is needed.
    # Bumps: change the tag here, then `nix flake update pi`.
    pi = {
      url = "github:earendil-works/pi/v1.10.0";
      inputs.nixpkgs.follows = "nixpkgs";
    };

    agentmemory = {
      url = "github:DWSR/agentmemory";
      inputs.nixpkgs.follows = "nixpkgs";
    };

    # Rex terminal multiplexer: the vendor flake packs the published release
    # binary and exports the Home Manager module `flakes/rex/` wraps. The
    # channel URL serves the newest stable release, `flake.lock` records that
    # release's immutable tarball URL, and `nix flake update rex` moves the
    # whole area (input + area lock) to the next one. The download is public.
    rex.url = "https://pkgs.superlogical.com/rex/nix/stable.tar.gz";

    # The nix-darwin module also manages feature policy and performs model
    # cleanup during activation. Keep the CLI package available system-wide;
    # configure Apple Intelligence policy manually with `pared wizard`.
    # Pinned to the 2.2.0 release plus the follow-up GUI runner commit: Swift
    # 6.2.4's type checker (the version in nixpkgs) cannot type-check the
    # single chained Subprocess.run argument expression at the tag, so the Nix
    # build fails. Drop the commit pin once upstream tags a release with it.
    pared.url = "github:4evy/pared/d135233e5855fe850546e038cb67ad6439458a61";

    # NixOS guest for the fabro Lima VM (configurations/fabro-vm): the
    # guest-side module provides lima-init (cidata boot-time setup) and the
    # lima-guestagent systemd service. Pinned to the release tag whose
    # image the VM boots by default (flakes/builders/modules/lima-vm.nix
    # `image` default). The guest shares the flake's nixpkgs.
    nixos-lima = {
      url = "github:nixos-lima/nixos-lima/v0.2.2";
      inputs.nixpkgs.follows = "nixpkgs";
      inputs.nixpkgs-unstable.follows = "nixpkgs";
    };

    # Stationary fabro-vm kernel input; `flakes/fabro-vm/boot.nix` selects
    # linuxPackages_latest from this pin. The released
    # nixos-lima v0.2.2 image was built from this nixpkgs rev (verified as
    # 26.05.20261008.7c8764b in the booted image) with upstream's own kernel
    # choice (lima.nix's linuxPackages_latest — NOT the 26.05 branch default
    # 6.18.55), so the same attr from this pin evaluates to the exact kernel
    # derivation the image already carries — guest rebuilds ship no kernel
    # at all. Deliberately NOT bumped with the flake's nixpkgs: kernel
    # updates unlock on nixos-lima image releases; bump this rev in lockstep
    # with them.
    nixpkgs-image.url = "github:NixOS/nixpkgs/7c8764b7c7b09b34f632464276218ef9090eaa11";

    # Personal host's Linux builder (replaces the removed linux-builder and
    # mac-builder VM machine records). The darwin module boots one
    # Virtualization.framework guest and registers it through Nix's
    # `external-builders` protocol, so this host needs Nix >= 2.32 (it runs
    # the pinned 2.36 engine). Its nixpkgs deliberately does NOT follow the
    # root: the macOS host binary builds against `apple-sdk_14`, which the
    # builder's own nixpkgs 25.05 branch carries and the root 26.11 pin has
    # dropped. Upstream's README also warns that adding the follows edge
    # before activation breaks the cached guest image bootstrap.
    nix-linux-builder = {
      url = "github:input-output-hk/nix-linux-builder";
    };

    # Hardware fact generator for physical hosts: run it on the machine to
    # produce a facter.json report from the pinned source. The NixOS module
    # that consumes the report (`hardware.facter.reportPath`) ships in
    # nixpkgs, so no separate modules input is needed.
    nixos-facter = {
      url = "github:nix-community/nixos-facter";
      inputs.nixpkgs.follows = "nixpkgs";
    };

    # Hardware-specific NixOS modules for physical hosts. The Beelink Mini S
    # and U59 profiles import the Jasper Lake CPU/GPU and PC/SSD modules from
    # this pin; follow the root nixpkgs so module and package definitions match.
    nixos-hardware = {
      url = "github:NixOS/nixos-hardware";
      inputs.nixpkgs.follows = "nixpkgs";
    };

    # Declarative GPT partition definitions for physical hosts: the layout
    # module exports `systemd.repart.partitions`, consumed by systemd-repart
    # for base-disk images, boot-time creation, and sysupdate partition slots.

  };

  outputs =
    {
      self,
      nixpkgs,
      ...
    }@inputs:
    import ./flake/outputs.nix {
      inherit self nixpkgs inputs;
    };
}
