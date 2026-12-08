{
  suites."Observer Suite".tests = [
    {
      name = "filled by observation";
      type = "unit";
      expected = {
        answer = 42;
      };
      actual = null;
    }
    {
      name = "warning observation";
      type = "unit";
      expected = {
        status = "success";
        warnings = [
          {
            code = "missing-builder-pin";
            message = "using the default builder";
            streams.stderr = "warning: no pin\n";
          }
        ];
        result = {
          pinned = false;
          value = [
            1
            {
              nested = null;
            }
          ];
        };
      };
      actual = null;
    }
    {
      name = "unselected case";
      type = "unit";
      expected = {
        kept = [
          1
          2
          3
        ];
      };
      actual = {
        kept = [
          1
          2
          3
        ];
      };
    }
  ];
}
