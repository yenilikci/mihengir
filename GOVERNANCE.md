# Governance

## Roles

- **Users** use the engine and report problems.
- **Contributors** submit issues, pull requests, reviews and documentation.
- **Maintainers** review and merge pull requests, triage issues, cut releases and decide the project's direction. They are listed in [`.github/CODEOWNERS`](.github/CODEOWNERS).

The project currently has one maintainer, [@yenilikci](https://github.com/yenilikci), who has the final say on decisions.

## How decisions are made

- Day-to-day changes are decided in pull request review.
- Changes to architecture, design principles, public API direction, licences of dependencies or the supported platforms are recorded as an [architecture decision record](docs/src/adr/README.md). An ADR is proposed in a pull request and stays open for comments for at least seven days unless it fixes an urgent problem.
- Maintainers aim for consensus. When there is none, the lead maintainer decides and records the reasons in the ADR.

## Becoming a maintainer

Contributors who have made sustained, high-quality contributions and reviews over several months may be invited by the existing maintainers. A new maintainer is added by a pull request to `CODEOWNERS` that the existing maintainers approve.

A maintainer who is inactive for a year may be moved to emeritus status, and may return by asking.

## Code of Conduct

Everyone in the project follows the [Code of Conduct](CODE_OF_CONDUCT.md). Maintainers enforce it.

## Changes to this document

Changes to governance follow the ADR process above.
