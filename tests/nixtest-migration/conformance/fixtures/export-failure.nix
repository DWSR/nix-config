{
  suites = {
    "Export Suite" = {
      tests = [
        {
          name = "export case";
          expected = 1;
          actual = throw "conformance export diagnostic: selected module exploded";
        }
      ];
    };
  };
}
