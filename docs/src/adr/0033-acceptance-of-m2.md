# 0033 Acceptance of M2

- Status: proposed
- Date: 2026-12-15

## Context

The plan accepts M2 when twenty example scripts build, the WebAssembly gate is passed, and "a model writes valid scripts from the cheat sheet alone". The first two are met: the examples and their tests are in the repository, and the same reports come out of the WebAssembly build. The third needs a definition. This one was written before any model had seen a task.

## Decision

**The test.** Two models, Claude Haiku and Claude Sonnet, each write one script for each of twelve tasks. A model gets `prompt.md` with the cheat sheet and one task, in a fresh conversation, and nothing else. The runs are subagents inside Claude Code, so a model also sees what Claude Code itself puts into a conversation, such as `AGENTS.md`. That file says nothing about the language. An answer for which a model used a tool is void, and the task is given again in a fresh conversation. Void answers are counted in the results.

**The tasks** are in `crates/mihengir/tests/acceptance/first`, in the words of an ordinary user and with exact dimensions. None is one of the example scripts or the script in the cheat sheet. The expected volumes and boxes are formulas in `crates/mihengir/tests/acceptance.rs`, derived without the kernel. A test shows that our own script for each task meets them, so the kernel can build every part.

| Task | What it needs |
|---|---|
| `staircase` | boxes, a loop |
| `pen_holder` | holes of a given depth, a grid |
| `dumbbell` | balls, a cylinder turned and placed |
| `hitch_pin` | stacking, a cross hole |
| `traffic_cone` | a cone, two named parts, a check for overlap |
| `bookcase` | a parameter for a number, equal spaces |
| `dimpled_cube` | cuts on all six faces |
| `tenon_joint` | two parts that fit with play, a check for overlap |
| `donut_mould` | a torus as a cutter |
| `grip_disc` | a pattern around an axis |
| `frame_bar` | a cut at 45 degrees without `sin` or `sqrt` |
| `cable_spool` | stacking on both sides, a calculated check |

**Two results for each answer.**

- **Valid**, the criterion of the plan: the script parses, evaluates and reports ok, and it names at least one part. A failed `expect` of its own makes a script not valid.
- **Correct**: it is also what the task asks for. The number of parts must be right, and their names where the task gives them. The volume may differ by 0.1%, and each side of the box of every part, and of all parts together, by 0.01 mm. The sides are compared in order of size, so a script may choose its axes. The moments of inertia may differ by 0.02% from those of our own script, which finds a hole in the wrong place. If the task asks for a parameter, the script must also be right for a second value of it.

**Pass marks.** For each of the two models:

| | Of 12 | A model that is right this often passes |
|---|---|---|
| Valid | at least 10 | 95%: 98 times in 100. 60%: 8 times in 100 |
| Correct | at least 9 | 90%: 97 times in 100. 50%: 7 times in 100 |

- Both models have to pass, because the test is about the cheat sheet. If only the stronger model can use it, it is not good enough for the agents that the project is made for.
- Not all twelve, because the answers are not deterministic, and an agent normally has a second try with the diagnostics.
- The mark for correct is lower. It also depends on how well a model understands a shape in words, which no cheat sheet teaches.
- Twelve answers are few. The marks tell a good sheet from a poor one, not 85% from 95%.

M2 is accepted if both models reach both marks. If a model passes valid but not correct, the criterion of the plan is met, but the maintainer decides with the answers in view.

**The second attempt.** An answer that is not valid goes back to the same conversation once, with the diagnostics and nothing else (`repair.md`). Its results are reported on their own and do not count towards the marks. An answer that is valid but not correct gets none, because the program has nothing to say about it.

**Failures of the engine** are ours. If an answer has an error from the boolean engine, an internal error or a spent budget of time or memory, a person reads the script. If it describes the part sensibly, the answer is left out of the model's count, the marks become "at most two not valid" and "at most three not correct" of the rest, and the script is listed in the results. If it does not, the answer counts as not valid, with the reason. More than two such failures in the 24 answers mean that M2 is not accepted without a decision of the maintainer.

**A second set.** If the results lead to a change of the cheat sheet, the first tasks no longer count as evidence. Six more tasks in `crates/mihengir/tests/acceptance/reserve` are kept for that case, and no model gets them before. The marks are then at least five valid and at least four correct of six. This is weaker evidence: a model that is right 60% of the time reaches five of six 23 times in 100.

| Task | What it needs |
|---|---|
| `napkin_holder` | walls flush with the sides |
| `peg_board` | a parameter for a number, a grid |
| `snowman` | balls that overlap by a given depth |
| `pipe_saddle` | a half-round channel, two holes |
| `matchbox` | two hollow parts that fit, a check for overlap |
| `rubber_foot` | a cone upside down, a widened hole |

**How to run it.** `ACCEPTANCE_DIR` names an empty directory outside the repository, and `ACCEPTANCE_SET=reserve` chooses the second set.

1. `cargo test -p mihengir --test acceptance write_prompts -- --ignored` writes the prompts.
2. A person or an agent gives each prompt to a model, and saves the answer, unchanged, as `<run>/<task>.md`, with a run for each model and attempt.
3. `cargo test -p mihengir --test acceptance check_answers -- --ignored` writes a table for each run, and the prompt for the second attempt next to each answer that is not valid.

No CI job calls a model. CI only checks that our own scripts still solve the tasks.

## Results

Open. To be filled in: the date, the commit of the cheat sheet, the exact models, the tables of both attempts, void answers, and failures of the engine.

## Consequences

- The tasks are public from now on, so later models may have seen them. Another acceptance needs new ones.
- The prompt holds one task at a time. How a model does in a long conversation, or when it changes a script, is not tested here.
- One task was changed while it was prepared: the dents of `dimpled_cube` were half balls, and the kernel refuses a ball whose centre lies on a side face of a box. The tasks therefore do not show how often a user meets a limit of the kernel.
