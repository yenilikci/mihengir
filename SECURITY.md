# Security policy

## Supported versions

`mihengir` has not had a release yet. Until 1.0, only the latest release and the `main` branch receive security fixes.

## Reporting a vulnerability

Please do not report security issues in public issues, discussions or pull requests.

Report them privately through GitHub: open <https://github.com/yenilikci/mihengir/security/advisories/new> and fill in the form. Include:

- the version or commit you tested;
- a script, file or command that reproduces the problem;
- what happens and what you expected;
- the impact as you understand it.

## What happens next

- You get an acknowledgement within 5 working days.
- We confirm or rule out the issue and agree a disclosure date with you, normally within 90 days of the report.
- The fix is released with a GitHub security advisory and a RustSec advisory where it applies. You are credited unless you ask not to be.

## Scope

In scope:

- escaping the script sandbox: reading or writing files outside the declared roots, network access, running programs;
- crashes, hangs or unbounded memory use caused by a script, a model file or an MCP request, in spite of the documented budgets;
- memory-safety bugs in dependencies reachable through the engine;
- tampering with release artefacts or the build pipeline.

Out of scope:

- geometry that is wrong but reported as a diagnostic; please open a normal issue;
- denial of service that needs a budget above the documented limits set by the operator;
- vulnerabilities in tools that are not part of this repository.
