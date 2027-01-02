
## Rules distilled from Kiro

Carry these into `.auto/prompt.md` (`## Constraints` / `## Off Limits`) and every
experiment loop:

- **Diff budget:** Prefer at most 500 changed lines per experiment and never
  exceed 1000 changed lines without explicit human approval. Simplify or split
  the change instead; do not drop required tests, checks, or artifacts to fit
  the limit.
- **Secrets:** Never invent, guess, commit, or log secret material. Use
  placeholders only in test fixtures, never in a real store, and never weaken
  keys, recipients, or encryption configuration.
- **Unavailable secrets:** When a check needs a secret or external service you
  do not have, record it as environment-blocked and continue with
  secret-independent work.
