{
  suites = {
    "Quotes 'n' lines" = {
      tests = [
        {
          name = "case 'quoted' with\nnewline";
          expected = "it's\na multiline 'value'";
          actual = "it's\na multiline 'value'";
        }
      ];
    };
  };
}
