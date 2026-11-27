{
  outputs = _: {
    value = builtins.readFile ./value.txt;
  };
}
