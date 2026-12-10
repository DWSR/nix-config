# Fixed root evaluator probe for the registration companion app. This fixture
# is copied into the store on its own, so it is deliberately self-contained:
# the app must match this literal diagnostic against the registry declaration,
# and a drift between the two fails instead of silently accepting a different
# evaluator error.
throw "nixtest root registration diagnostic: the unrelated host contract was rejected"
