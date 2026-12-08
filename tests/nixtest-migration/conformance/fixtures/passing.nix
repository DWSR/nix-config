{
  suites = {
    "Contract Suite" = {
      tests = [
        {
          name = "first case";
          expected = {
            answer = 42;
            label = "first";
          };
          actual = {
            answer = 42;
            label = "first";
          };
        }
        {
          name = "second case";
          expected = [
            1
            2
            3
          ];
          actual = [
            1
            2
            3
          ];
        }
      ];
    };
  };
}
