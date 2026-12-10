# Test-only sentinel host/probe. The registration conformance driver puts this
# module in a sibling registry family and asserts that selecting or forcing the
# registration family never evaluates it; selecting the poisoned family
# explicitly must fail with this diagnostic.
throw "nixtest root registration: unrelated host was evaluated"
