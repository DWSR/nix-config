# Root-owned Git MCP signing Nixtest cases (spec nixtest-root-contracts, task
# 2.8; Requirements 1.1-1.4, 2.1-2.4, 3.1-3.3, 4.1-4.4, 5.1-5.4).
#
# The subjects are the actual personal Darwin Home Manager configuration and
# the same host extended with the fixed signing declarations in
# `fixtures/git-mcp-signing/`. The cases compare the rendered mcp_config
# enrollment, the production signer/admin package defaults, the exact
# git-mcp-only signing environment, the adjacent Git/SSH configuration, and
# the accepted 16 KiB SSH-SK application. No host is activated, no admin CLI
# runs, and no secret or private key material is read. The fixed negative
# declarations are evaluated by the lazy companion app
# `nixtest-eval-root-git-mcp-signing`.
{
  lib,
  personal,
  withSigningFixture,
  ...
}:
let
  fixture = builtins.fromJSON (builtins.readFile ./fixtures/git-mcp-signing/cases.json);

  personalEnrollment = fixture.personalEnrollment;
  fixtureEnrollment = fixture.fixtureEnrollment;
  expectedHostGit = fixture.expectedHostGit;
  expectedGlobalGitSigning = fixture.expectedGlobalGitSigning;
  expectedSsh = fixture.expectedSsh;

  controlCase = "isolated-enabled";
  activeMarkerPath = "git-mcp-secure-enclave-signing/active.json";

  personalStubPath = "${personalEnrollment.stateDir}/identities/${personalEnrollment.ctkPublicKeyHash}/id_ecdsa_sk_rk";
  fixtureStubPath = "${fixtureEnrollment.stateDir}/identities/${fixtureEnrollment.ctkPublicKeyHash}/id_ecdsa_sk_rk";

  signingEnvironmentNames = [
    "GIT_SIGN_COMMITS"
    "GIT_CONFIG_COUNT"
    "GIT_CONFIG_KEY_0"
    "GIT_CONFIG_VALUE_0"
    "GIT_CONFIG_KEY_1"
    "GIT_CONFIG_VALUE_1"
    "GIT_CONFIG_KEY_2"
    "GIT_CONFIG_VALUE_2"
    "GIT_CONFIG_KEY_3"
    "GIT_CONFIG_VALUE_3"
    "SSH_SK_PROVIDER"
    "KEYCHAIN_CERTIFICATES"
    "GIT_MCP_SIGNING_CTK_HASH"
    "GIT_MCP_SIGNING_PUBLIC_KEY"
    "GIT_MCP_SIGNING_FINGERPRINT"
    "GIT_MCP_SIGNING_STUB"
  ];

  hardenedEnvironment = {
    MCP_SESSION_MODE = "stateless";
    STORAGE_PROVIDER_TYPE = "in-memory";
  };

  rendered =
    config:
    builtins.fromJSON (
      builtins.unsafeDiscardStringContext config.xdg.configFile."mcpproxy/mcp_config.json".text
    );

  servers =
    config:
    builtins.listToAttrs (
      map (server: {
        name = server.name;
        value = server;
      }) (rendered config).mcpServers
    );

  gitMcpEntries =
    config: builtins.filter (server: server.name == "git-mcp") (rendered config).mcpServers;

  signingConfig = config: config.home.mcp.gitMcpSigning;

  activeMarker =
    config:
    builtins.fromJSON (
      builtins.unsafeDiscardStringContext config.xdg.configFile.${activeMarkerPath}.text
    );

  otherServerEnvironments =
    config:
    builtins.listToAttrs (
      map (server: {
        name = server.name;
        value = server.env or { };
      }) (builtins.filter (server: server.name != "git-mcp") (rendered config).mcpServers)
    );

  signingEnvironmentViolations =
    config:
    let
      environments = otherServerEnvironments config;
    in
    builtins.concatMap (
      serverName:
      map (name: "${serverName}:${name}") (
        builtins.filter (name: builtins.hasAttr name environments.${serverName}) (
          signingEnvironmentNames ++ [ "SSH_AUTH_SOCK" ]
        )
      )
    ) (builtins.attrNames environments);

  adjacentConfig = config: {
    git = {
      authorName = config.programs.git.settings.user.name;
      authorEmail = config.programs.git.settings.user.email;
      signingKey = config.programs.git.signing.key;
      format = config.programs.git.signing.format;
      signByDefault = config.programs.git.signing.signByDefault;
      signer = config.programs.git.signing.signer;
    };
    ssh = {
      extraConfig = config.programs.ssh.extraConfig;
      settings = config.programs.ssh.settings."*".data;
    };
  };

  hardenedEnvironmentOf = environment: {
    inherit (environment) MCP_SESSION_MODE STORAGE_PROVIDER_TYPE;
  };

  commandMatches =
    command: builtins.match ".*/[^/]*git-mcp-server-[^/]+/bin/git-mcp-server" command != null;

  packageNames = config: map (package: package.name or package.pname or "") config.home.packages;

  packageNameOf = package: package.name or package.pname or "";

  markerValue = enrollment: {
    inherit (enrollment)
      stateDir
      identityLabel
      ctkPublicKeyHash
      sshPublicKey
      sshFingerprint
      githubSigningKeyRegistered
      ;
  };

  splitPublicKey = enrollment: lib.splitString " " enrollment.sshPublicKey;

  publicKeyType = enrollment: builtins.elemAt (splitPublicKey enrollment) 0;

  publicKeyBase64 = enrollment: builtins.elemAt (splitPublicKey enrollment) 1;

  sshSk16KiB = lib.removeSuffix "\n" (builtins.readFile ./fixtures/git-mcp-signing/ssh-sk-16k.pub);

  personalRendered = rendered personal;
  personalServers = servers personal;
  personalGitMcp = personalServers."git-mcp";
  personalSigning = signingConfig personal;
  personalPackages = packageNames personal;
  personalAdjacent = adjacentConfig personal;

  fixtureEnabled = withSigningFixture { case = controlCase; };
  fixtureEnabledServers = servers fixtureEnabled;
  fixtureEnabledGitMcp = fixtureEnabledServers."git-mcp";
  fixtureEnabledSigning = signingConfig fixtureEnabled;
  fixtureEnabledPackages = packageNames fixtureEnabled;

  fixtureExpectedEnvironment = hardenedEnvironment // {
    GIT_SIGN_COMMITS = "true";
    GIT_CONFIG_COUNT = "4";
    GIT_CONFIG_KEY_0 = "commit.gpgSign";
    GIT_CONFIG_VALUE_0 = "true";
    GIT_CONFIG_KEY_1 = "gpg.format";
    GIT_CONFIG_VALUE_1 = "ssh";
    GIT_CONFIG_KEY_2 = "gpg.ssh.program";
    GIT_CONFIG_VALUE_2 = lib.getExe fixtureEnabledSigning.signerPackage;
    GIT_CONFIG_KEY_3 = "user.signingKey";
    GIT_CONFIG_VALUE_3 = fixtureEnabledSigning.stubPath;
    SSH_SK_PROVIDER = fixtureEnabledSigning.signerPackage.providerPath;
    KEYCHAIN_CERTIFICATES = fixtureEnabledSigning.ctkPublicKeyHash;
    GIT_MCP_SIGNING_CTK_HASH = fixtureEnabledSigning.ctkPublicKeyHash;
    GIT_MCP_SIGNING_PUBLIC_KEY = fixtureEnabledSigning.sshPublicKey;
    GIT_MCP_SIGNING_FINGERPRINT = fixtureEnabledSigning.sshFingerprint;
    GIT_MCP_SIGNING_STUB = fixtureEnabledSigning.stubPath;
  };

  noCommentKey = "${publicKeyType fixtureEnrollment} ${publicKeyBase64 fixtureEnrollment}";
  commentKey = "${noCommentKey} fixture comment";

  fixtureNoComment = withSigningFixture {
    case = controlCase;
    sshPublicKey = noCommentKey;
  };

  fixtureWithComment = withSigningFixture {
    case = controlCase;
    sshPublicKey = commentKey;
  };

  fixtureLargeApplication = withSigningFixture {
    case = controlCase;
    sshPublicKey = sshSk16KiB;
  };
in
{
  suites."root/git-mcp-signing".tests = [
    {
      name = "personal host renders its signing enrollment";
      type = "unit";
      expected = {
        serverNamesIncludeGitMcp = true;
        gitMcpCount = 1;
        gitMcp = {
          name = "git-mcp";
          protocol = "stdio";
          enabled = true;
          quarantined = false;
          args = [ ];
          commandMatches = true;
          hardenedEnv = hardenedEnvironment;
          hasSshAuthSock = false;
        };
        signing = {
          enable = true;
          stubPath = personalStubPath;
        };
        activeMarker = markerValue personalEnrollment;
        gitMcpSigningEnv = {
          GIT_SIGN_COMMITS = "true";
          GIT_MCP_SIGNING_CTK_HASH = personalEnrollment.ctkPublicKeyHash;
          GIT_MCP_SIGNING_PUBLIC_KEY = personalEnrollment.sshPublicKey;
          GIT_MCP_SIGNING_FINGERPRINT = personalEnrollment.sshFingerprint;
          GIT_MCP_SIGNING_STUB = personalStubPath;
        };
        otherSigningEnvironmentViolations = [ ];
        adjacent = {
          git = expectedHostGit // expectedGlobalGitSigning;
          ssh = expectedSsh;
        };
      };
      actual = {
        serverNamesIncludeGitMcp = builtins.elem "git-mcp" (builtins.attrNames personalServers);
        gitMcpCount = builtins.length (gitMcpEntries personal);
        gitMcp = {
          inherit (personalGitMcp)
            name
            protocol
            enabled
            quarantined
            args
            ;
          commandMatches = commandMatches personalGitMcp.command;
          hardenedEnv = hardenedEnvironmentOf personalGitMcp.env;
          hasSshAuthSock = personalGitMcp.env ? SSH_AUTH_SOCK;
        };
        signing = {
          inherit (personalSigning) enable stubPath;
        };
        activeMarker = activeMarker personal;
        gitMcpSigningEnv = {
          inherit (personalGitMcp.env)
            GIT_SIGN_COMMITS
            GIT_MCP_SIGNING_CTK_HASH
            GIT_MCP_SIGNING_PUBLIC_KEY
            GIT_MCP_SIGNING_FINGERPRINT
            GIT_MCP_SIGNING_STUB
            ;
        };
        otherSigningEnvironmentViolations = signingEnvironmentViolations personal;
        adjacent = personalAdjacent;
      };
    }
    {
      name = "real-host signing installs production tools so admin is runnable before enrollment";
      type = "unit";
      expected = {
        enable = true;
        signerPackageName = "git-mcp-secure-enclave-signer";
        signerProviderPath = "/usr/lib/ssh-keychain.dylib";
        adminPackageName = "git-mcp-secure-enclave-admin";
        installsSignerBeforeEnrollment = true;
        installsAdminBeforeEnrollment = true;
        installsAcceptanceClient = true;
      };
      actual = {
        inherit (personalSigning) enable;
        signerPackageName = packageNameOf personalSigning.signerPackage;
        signerProviderPath = builtins.unsafeDiscardStringContext personalSigning.signerPackage.providerPath;
        adminPackageName = packageNameOf personalSigning.adminPackage;
        installsSignerBeforeEnrollment = builtins.elem "git-mcp-secure-enclave-signer" personalPackages;
        installsAdminBeforeEnrollment = builtins.elem "git-mcp-secure-enclave-admin" personalPackages;
        installsAcceptanceClient = builtins.elem "git-mcp-secure-enclave-acceptance" personalPackages;
      };
    }
    {
      name = "an isolated enabled declaration overlays exact signing configuration only onto git-mcp";
      type = "unit";
      expected = {
        activeMarkerPath = activeMarkerPath;
        hasActiveMarker = true;
        activeMarker = markerValue fixtureEnrollment;
        gitMcpCount = 1;
        gitMcpEnv = fixtureExpectedEnvironment;
        gitMcpEnvHasSshAuthSock = false;
        otherServerEnvironments = otherServerEnvironments personal;
        otherSigningEnvironmentViolations = [ ];
        adjacent = personalAdjacent;
        signing = {
          enable = true;
          stateDir = fixtureEnrollment.stateDir;
          stubPath = fixtureStubPath;
        };
        installsSignerPackage = true;
        installsAdminPackage = true;
        installsAcceptanceClient = true;
      };
      actual = {
        activeMarkerPath = activeMarkerPath;
        hasActiveMarker = builtins.hasAttr activeMarkerPath fixtureEnabled.xdg.configFile;
        activeMarker = activeMarker fixtureEnabled;
        gitMcpCount = builtins.length (gitMcpEntries fixtureEnabled);
        gitMcpEnv = fixtureEnabledGitMcp.env;
        gitMcpEnvHasSshAuthSock = fixtureEnabledGitMcp.env ? SSH_AUTH_SOCK;
        otherServerEnvironments = otherServerEnvironments fixtureEnabled;
        otherSigningEnvironmentViolations = signingEnvironmentViolations fixtureEnabled;
        adjacent = adjacentConfig fixtureEnabled;
        signing = {
          inherit (fixtureEnabledSigning) enable stateDir stubPath;
        };
        installsSignerPackage = builtins.elem "git-mcp-secure-enclave-signer" fixtureEnabledPackages;
        installsAdminPackage = builtins.elem "git-mcp-secure-enclave-admin" fixtureEnabledPackages;
        installsAcceptanceClient = builtins.elem "git-mcp-secure-enclave-acceptance" fixtureEnabledPackages;
      };
    }
    {
      name = "an isolated enabled declaration accepts normal optional SSH-SK public-key comments";
      type = "unit";
      expected = {
        noComment = noCommentKey;
        withComment = commentKey;
      };
      actual = {
        noComment = (activeMarker fixtureNoComment).sshPublicKey;
        withComment = (activeMarker fixtureWithComment).sshPublicKey;
      };
    }
    {
      name = "enabled signing accepts a 16 KiB non-NUL SSH-SK application";
      type = "unit";
      expected = {
        sshPublicKey = sshSk16KiB;
        keyLineLength = 22055;
        withinAcceptedLineBound = true;
      };
      actual = {
        sshPublicKey = (activeMarker fixtureLargeApplication).sshPublicKey;
        keyLineLength = builtins.stringLength sshSk16KiB;
        withinAcceptedLineBound = builtins.stringLength sshSk16KiB <= 64 * 1024;
      };
    }
  ];
}
