# 0019 Disclose AI assistance in one line

- Status: accepted
- Date: 2026-12-15

## Context

Most changes in this project are written by AI coding agents working from task briefs. `CONTRIBUTING.md` asked each pull request to name the tools used, and said that a human reviews and understands every line before submission. Plan section 10 listed "human review on kernel PRs" as the mitigation for generated code outrunning review.

In practice the disclosures were written differently in every pull request. Some named models, some described the agent setup, and several said that the maintainer reviews every line before merging. That did not describe how changes were accepted: the maintainer approved merges on the strength of CI and of the full robustness corpus run on the change merged with `main`. The repository is public now, so the descriptions should be uniform and accurate.

## Decision

- Each pull request discloses AI assistance in one line in its "AI assistance" section, for example `AI-assisted (code, tests, docs) from a maintainer brief.`, or `None.`. The line names no models, products or agent setup.
- A change is accepted when it passes CI and carries its own tests. A kernel change must also pass the full robustness corpus, run on the change merged with the current `main`, with no wrong results and no new typed errors.
- The maintainer approves every merge and answers for what is merged.
- Plan section 10 is updated to match. The AI-assistance sections of pull requests #1 to #21 are rewritten to the one-line form.

## Consequences

- Contributors, human or agent, see one rule that matches what happens.
- Correctness rests on tests, the corpus and CI rather than on a promise of line-by-line review. The corpus, the property tests and the exact verification layer carry that weight.
