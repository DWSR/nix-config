{
  skip = "contract-skip";
  suites = {
    "Skip Suite" = {
      tests = [
        {
          name = "skipped case";
          expected = 1;
          actual = 1;
        }
      ];
    };
  };
}
