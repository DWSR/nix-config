{
  inputs.b.url = "path:../b";

  outputs = { b, ... }: {
    inherit (b) value;
  };
}
