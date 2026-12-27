# Resolve direct GitHub flake inputs from a committed flake.lock.
# Fixtures use this so they do not carry duplicate input pins that drift
# behind the root/area lockfiles.
{ lockPath }:
let
  lock = builtins.fromJSON (builtins.readFile lockPath);
  root = lock.nodes.${lock.root or "root"};
  flake =
    name:
    let
      ref = root.inputs.${name};
      node = lock.nodes.${if builtins.isList ref then builtins.elemAt ref 0 else ref};
      pin = node.locked or node;
      refString =
        if pin.type == "github" then
          "github:${pin.owner}/${pin.repo}/${pin.rev}?narHash=${pin.narHash}"
        else
          throw "lock-inputs: unsupported input type for '${name}': ${pin.type}";
    in
    builtins.getFlake refString;
in
{
  inherit lock flake;
}
