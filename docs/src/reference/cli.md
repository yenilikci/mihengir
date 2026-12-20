# Command line

One program, `mihengir`, builds scripts, draws and exports their parts, and explains errors.

```sh
mihengir build bracket.star -p width=60mm
mihengir check bracket.star flange.star
mihengir view bracket.star --output bracket.png --from front
mihengir export bracket.star --output bracket.stl --tolerance 0.01
mihengir explain E_EMPTY_BODY
mihengir docs cheat-sheet
```

The help of the commands below is what the program prints; a test compares the two.

<!-- help: mihengir -->
```text
Solid modelling from scripts, for people and for AI agents

Usage: mihengir <COMMAND>

Commands:
  build    Build a script and print the report
  check    Check scripts with their default parameters and print what is wrong
  mcp      Serve the tools `build` and `view` to an MCP client
  view     Draw one part of a script as a PNG image
  export   Write one part of a script as a mesh, in STL or GLB by the file name
  explain  Explain an error code, such as `E_EMPTY_BODY`
  docs     Print the documentation of the script language
  help     Print this message or the help of the given subcommand(s)

Options:
  -h, --help     Print help
  -V, --version  Print version

Exit codes:
  0    The command did what it says
  1    The script, an expectation or the geometry failed
  2    The command or its options are wrong
  3    A file could not be read or written
  4    A limit or an interruption ended the build
  101  The engine has a bug; please report it

Results go to the standard output, everything else to the standard error.
```

## Results and messages

`build`, `view` and `export` print the report of the build; for `check` see [below](#check). With `--json` it has the same content as JSON. `view` and `export` add what they wrote: a last line in the text, and the field `written` in JSON, which is `null` if there is no file. Reports also go to the standard output if the build failed, so a caller always finds them in the same place. `stopped` in JSON, and the line `stopped early` in the text, name the limit that ended a build, also if there were too many errors to list its own. `engine_error` in JSON, and the line `engine error` in the text, say that the engine made a mistake; the code is then 101. In JSON, control characters, marks of the writing direction and invisible characters, such as the zero-width space, variation selectors and tags, are written as `\u` sequences. The standard error has only problems that the report does not know, such as a file that cannot be written. If the process had to end inside a step that cannot be interrupted, there may be no report at all.

## Exit codes

| Code | Meaning | Examples |
|---|---|---|
| 0 | The command did what it says | The script is ok, and the file is written |
| 1 | The script, an expectation or the geometry failed | A syntax error, a failed `expect`, no part to export |
| 2 | The command or its options are wrong | An unknown option, a part or a parameter that does not exist, a parameter value out of range or in a wrong unit, an unknown error code |
| 3 | A file could not be read or written | No such script, the output file exists, a full disk |
| 4 | A limit or an interruption ended the build | The time limit, too many steps, Ctrl-C |
| 101 | The engine has a bug | Please report it |

The higher the code, the more serious: 0, 1, 2, 3, 4, 101. With 1 the script is known to be wrong, with 3 and 4 it is not known whether it is, and 101 is a fault of the engine. If a script both has errors and passes a limit, the code is 4, because the report is not complete. If the result itself cannot be written, for example because the reader of a pipe has gone, the code is at least 3, and the standard error says so.

## build

<!-- help: mihengir build -->
```text
Build a script and print the report

Usage: mihengir build [OPTIONS] <SCRIPT>

Arguments:
  <SCRIPT>  The script, or `-` for the standard input

Options:
  -p, --param <NAME=VALUE>    Set a parameter, as `width=60mm`; repeat it for more
      --time-limit <SECONDS>  Stop after this time; the process ends at most about a second later [default: 30]
      --memory-limit <MIB>    Stop when the geometry needs more memory than this, by an estimate [default: 1024]
      --json                  Print the report as JSON
  -h, --help                  Print help
```

A parameter is a name and a number with an optional unit: `mm`, `cm`, `m`, `inch`, `deg`, `rad`, or an area or a volume such as `mm2`. `60mm` and `60*mm` mean the same. Some shells, such as zsh, expand `*`, so put quotes around the second form. A number without a unit is in millimetres or degrees if the parameter is a length or an angle.

## check

<!-- help: mihengir check -->
```text
Check scripts with their default parameters and print what is wrong

Usage: mihengir check [OPTIONS] <SCRIPT>...

Arguments:
  <SCRIPT>...  The scripts; `-` is the standard input

Options:
      --time-limit <SECONDS>  Stop after this time; the process ends at most about a second later [default: 30]
      --memory-limit <MIB>    Stop when the geometry needs more memory than this, by an estimate [default: 1024]
      --json                  Print one JSON document with an entry for each script
  -h, --help                  Print help
```

`build` is for one script: it shows everything about the result, and takes parameters. `check` is for many scripts, for example in CI: it uses their default parameters and prints for each one whether it is ok, the checks that did not pass, and the diagnostics.

```text
ok  bracket.star  checks 2/2 pass
failed  flange.star  checks 0/1 pass
  failed flange.star:7:1 wall thickness
error[E_EXPECTATION_FAILED]: wall thickness: the value is not as expected
 --> flange.star:7:1
  measured = 3 mm; expected = 4 mm
checked 2 scripts: 1 ok, 1 failed
```

Nothing that happens to one script keeps the others from being checked. Each has a process of its own, so the limits count for each script, also if its process has to be ended. The last line has the totals, and the exit code is the most serious one of all scripts. Reading a script counts towards its time limit. Do not run two commands at the same time that read one file as their shared standard input: they can disturb each other. Ctrl-C ends the check: the script that is being checked and those after it count as stopped.

| State | Code | |
|---|---|---|
| `ok` | 0 | Also a script without parts, which gets a warning |
| `failed` | 1 | The script or an expectation failed |
| `unreadable` | 3 | The script could not be read, is a pipe, a device or a folder, or its process could not start |
| `stopped` | 4 | A limit or an interruption |
| `crashed` | 101 | The engine has a bug, or the operating system ended the process, for example for its use of memory |

With `--json` there is one document at the end. `files` has an entry for each script in the order of the arguments, with `file`, `state`, `exit_code`, `message`, `stopped`, `engine_error`, `checks` and `diagnostics`; the last four are those of the report, or `null` if there is none. `totals` has the number of scripts in each state, `exit_code` the one of the command, and `ok` whether all are ok. A script that cannot be read is part of the result, so `check` reports it on the standard output.

## view

<!-- help: mihengir view -->
```text
Draw one part of a script as a PNG image

Usage: mihengir view [OPTIONS] --output <FILE> <SCRIPT>

Arguments:
  <SCRIPT>  The script, or `-` for the standard input

Options:
  -p, --param <NAME=VALUE>    Set a parameter, as `width=60mm`; repeat it for more
      --time-limit <SECONDS>  Stop after this time; the process ends at most about a second later [default: 30]
      --memory-limit <MIB>    Stop when the geometry needs more memory than this, by an estimate [default: 1024]
  -o, --output <FILE>         The file to write
      --part <NAME>           The part to write, if the script has more than one
      --force                 Replace the file if it exists
      --from <FROM>           The side of the part that faces the camera [default: iso] [possible values: iso, front, back, left, right, top, bottom]
      --json                  Print the report as JSON
  -h, --help                  Print help
```

The image is a PNG of 512 × 512 pixels.

## export

<!-- help: mihengir export -->
```text
Write one part of a script as a mesh, in STL or GLB by the file name

Usage: mihengir export [OPTIONS] --output <FILE> <SCRIPT>

Arguments:
  <SCRIPT>  The script, or `-` for the standard input

Options:
  -p, --param <NAME=VALUE>    Set a parameter, as `width=60mm`; repeat it for more
      --time-limit <SECONDS>  Stop after this time; the process ends at most about a second later [default: 30]
      --memory-limit <MIB>    Stop when the geometry needs more memory than this, by an estimate [default: 1024]
  -o, --output <FILE>         The file to write
      --part <NAME>           The part to write, if the script has more than one
      --force                 Replace the file if it exists
      --tolerance <MM>        How far the mesh may be from the exact shape, in mm [default: 0.005]
      --json                  Print the report as JSON
  -h, --help                  Print help
```

The end of the file name gives the format: `.stl` for binary STL in millimetres, `.glb` for binary glTF in metres.

`view` and `export` write one part, and only if the whole build is ok. They write to a temporary file in the same folder and then give it its name, so there is never a part of a file under that name. An existing file stays unless `--force` is given. On disks without hard links, such as many USB sticks, a file that another program makes in the instant before the last step is replaced.

The tolerance in the report is how far the file can be from the exact shape: the one that was asked for, and the rounding of the coordinates to the 32-bit numbers of both formats. The rounding matters for large parts: near 100,000 mm it is several thousandths of a millimetre.

`--force` replaces a link with the new file and leaves the target of the link alone. It never replaces the script itself, also if the script comes from the standard input. On Windows the program cannot tell which file the standard input reads, so do not send the script from the file that you write to.

## explain

<!-- help: mihengir explain -->
```text
Explain an error code, such as `E_EMPTY_BODY`

Usage: mihengir explain [OPTIONS] <CODE>

Arguments:
  <CODE>  The code

Options:
      --json  Print the page as JSON
  -h, --help  Print help
```

## docs

<!-- help: mihengir docs -->
```text
Print the documentation of the script language

Usage: mihengir docs [OPTIONS] [PAGE]

Arguments:
  [PAGE]  The page to print (defaults to the cheat sheet and reference) [possible values: cheat-sheet, reference, font-licence]

Options:
      --json  Print the pages as JSON
  -h, --help  Print help
```

## mcp

Serves the engine to a language model. The page [MCP server](mcp.md) describes the tools and how to connect a client.

<!-- help: mihengir mcp -->
```text
Serve the tools `build` and `view` to an MCP client

Usage: mihengir mcp [OPTIONS]

Options:
      --time-limit <SECONDS>  Stop after this time; the process ends at most about a second later [default: 30]
      --memory-limit <MIB>    Stop when the geometry needs more memory than this, by an estimate [default: 1024]
  -h, --help                  Print help
```

## Limits

The time limit counts from the moment the script is read and includes drawing or exporting. The build stops at it by itself, except inside a step that cannot be interrupted, such as turning a huge number into text. For that case the process ends at most about a second after the limit, with code 4 and without a file. A drawing or a mesh that is ready only after the limit is not written either.

Ctrl-C works in the same way. A second Ctrl-C ends the process at once, also while it is writing. Only then can it leave a temporary file.

The memory limit covers the geometry, by an estimate from its size: first that of the build, and then that of the mesh and the file, with 1 KiB for each triangle, and 32 MiB for an image. The script itself has at most 128 MiB for its values, or the limit if that is less.

**The limits are not a security boundary.** They stop mistakes, and they do not cover this:

- Memory is counted, not capped. One step can allocate more before the next check, until the operating system refuses or ends the process. The time limit does not help if that takes less time.
- If the operating system ends the process, or the process runs out of stack, the exit code is one of the operating system and not in the table above. Only `check` survives that and goes on with the next script.
- A process that is killed while it writes, also by a second Ctrl-C, can leave a file named `.mihengir-….tmp`.
- Writing the file has no time limit, and neither has reading the script, except in `check`. `build`, `view` and `export` wait as long as a person or a pipe takes to send the script. A slow network disk can hold up all commands.

To run the scripts of people you do not trust, use a container or a similar sandbox with its own limits for memory, time and files.
