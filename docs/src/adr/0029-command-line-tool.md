# 0029 Command-line tool

- Status: accepted
- Date: 2026-12-15

## Context

Plan section 3.8 names the commands of the `mihengir` binary and asks for `--json`, documented exit codes and stdin support. It leaves open what the codes are, how a command with a file treats several parts, and how the process ends if a step of the build does not return. ADR 0023 and ADR 0028 say that the limits of a script are not a security boundary and that some steps cannot be interrupted.

## Decision

**Milestone M2 has `build`, `check`, `view`, `export`, `explain` and `docs`.** `mcp` is task M2.6, and `query` and `serve` belong to M5. There are no placeholders for them.

**`build` is for one script and `check` for many.** `build` takes parameters and prints the whole report. Neither writes a file, so with the same arguments `check` would only repeat `build`. Instead, `check` takes one or more scripts, always with their default parameters, and prints for each one the state, the checks that did not pass and the diagnostics, then the totals. That suits CI and the examples of a project; trying a value is `build -p`. A script without parts is ok with a warning in both.

**`check` runs each script in a process of its own**, by starting the same program with the hidden command `check-one`. That process gets the open file as its standard input, so it reads what `check` has tested to be a regular file. A step that does not return can only be ended with its process. On threads, it would go on taking time and memory from the scripts after it. It also means that a script that runs out of memory or stack does not end the check. A failure of one script never stops the others; only Ctrl-C does.

**Exit codes**: 0 for success, 1 if the script, an expectation or the geometry failed, 2 for wrong usage, 3 for input and output, 4 for a limit or an interruption, and 101 for a panic, which is what Rust uses. A higher code is more serious, and `check` gives the highest of its scripts: 1 says that the script is wrong, 3 and 4 that it is not known whether it is, and 101 that the engine is. A build with errors that also passed a limit gives 4, because its report is not complete. A parameter value that does not fit gives 2, as an unknown part does. If a result cannot be printed, the more serious of the two codes counts. The cause of a stop is a field of the report of its own, because the list of errors has a limit and can leave it out. Two kinds of limit give 1: text that is too long and nesting that is too deep are properties of the script, and more time or memory does not help.

**Reports go to the standard output, also of failed builds.** The standard error has only what the report does not know.

**The build runs on a thread and the main thread has the last word.** The build stops at its limits by itself. If it has not ended one second after the time limit or after Ctrl-C, the main thread ends the process. The build makes files in memory only, and the main thread writes them when it has the whole content, so ending the process leaves no part of a file. A file that is ready only in the second of grace is refused, so the limit is the one that was given. The other choice was a child process that the parent kills. It gives the same promise for time, and is needed only to limit memory too, which the standard library cannot do.

**The memory limit covers the mesh and the file too.** It gives the number of triangles they may have, as the kernel does for its own meshes: 1 KiB for each, about twice what exports took, and 128 bytes for each pixel of an image.

**The second Ctrl-C ends the process at once.** The first one asks the build to stop, and has no effect while a result is being written.

**A file appears as a whole or not at all.** It is written to a temporary file in the same folder, which then gets its name. Without `--force` the name is given as a hard link, because that fails if the name is taken, where a rename would replace the file. File systems without hard links get a check and a rename, with a short gap between the two.

**One file has one part.** The exporters and the renderer take one body. If a script has several parts, `--part` must name one, and the error lists them. Choosing the first one, or joining all, would be a guess.

**The end of the file name gives the format**, and other names are refused.

**Parameter values use the units of the scripts**, as `60*mm`, and also as `60mm`, because shells such as zsh expand the `*`. Expressions are not accepted.

**`ctrlc` is a new dependency** (MIT or Apache-2.0). The standard library cannot handle Ctrl-C, and the workspace forbids the `unsafe` code that calling the operating system takes.

## Consequences

- The process ends in time also for scripts that keep one step busy. It does not cap its memory: one step can allocate until the operating system ends the process, with an exit code of its own. Scripts of others still need a sandbox, and the page about the command line says so.
- If the process has to be ended inside the build, there is no report, only a message and code 4.
- Writing the file is outside the time limit, and so is reading the script, as a person can be typing it. `check` refuses everything but regular files and the standard input, which has to arrive within the limit, so nothing there can wait for ever.
- The stated tolerance of a mesh includes the rounding of its coordinates to 32 bits, so it can be a little larger than the one asked for.
- Ctrl-C is tested on Linux and macOS. Sending it on Windows takes `unsafe` code, so it is not tested there.
