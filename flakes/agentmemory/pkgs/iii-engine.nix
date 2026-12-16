_: final: _prev:
let
  system = final.stdenv.hostPlatform.system;
  supportedSystems = [
    "aarch64-darwin"
  ];
  requireSupported =
    value:
    if builtins.elem system supportedSystems then
      value
    else
      throw "Unsupported iii-engine system: ${system}";

  # AgentMemory pinned compatible iii-engine v0.19.7 release.
  iiiVersion = "0.19.7";
  iiiRevision = "iii/v${iiiVersion}";
  iiiSources = {
    "aarch64-darwin" = final.fetchurl {
      url = "https://github.com/iii-hq/iii/releases/download/${iiiRevision}/iii-aarch64-apple-darwin.tar.gz";
      hash = "sha256-0MdG3DfgE872JGnsPqJitj49Ygf4N3aJ2AFs0ncXpVU=";
    };
  };

  iiiEngine = requireSupported (
    final.stdenvNoCC.mkDerivation {
      pname = "iii-engine";
      version = iiiVersion;
      src = iiiSources.${system};
      dontUnpack = true;
      dontFixup = true;

      installPhase = ''
        runHook preInstall
        mkdir -p "$out/bin"
        tar -xzf "$src" -C "$out/bin"
        chmod 0555 "$out/bin/iii"
        runHook postInstall
      '';

      passthru = {
        sourceRevision = iiiRevision;
      };

      meta = with final.lib; {
        description = "Pinned iii persistence engine for AgentMemory";
        homepage = "https://github.com/iii-hq/iii";
        license = licenses.elastic20;
        mainProgram = "iii";
        platforms = supportedSystems;
      };
    }
  );
in
{
  iii-engine = iiiEngine;
}
