{
  inputs.a.url = "path:./flakes/a";

  outputs = { a, ... }: {
    inherit (a) value;
  };
}
