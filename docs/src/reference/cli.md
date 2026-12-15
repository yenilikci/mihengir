# Command line

One program, `mihengir`, builds scripts, draws and exports their parts, and explains errors.

```sh
mihengir build bracket.star -p width=60mm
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

`build`, `view` and `export` print the report of the build. With `--json` it has the same content as JSON. `view` and `export` add what they wrote: a last line in the text, and the field `written` in JSON, which is `null` if there is no file. Reports also go to the standard output if the build failed, so a caller always finds them in the same place. The standard error has only problems that the report does not know, such as a file that cannot be written. If the process had to end inside a step that cannot be interrupted, there may be no report at all.

## Exit codes

| Code | Meaning | Examples |
|---|---|---|
| 0 | The command did what it says | The script is ok, and the file is written |
| 1 | The script, an expectation or the geometry failed | A syntax error, a failed `expect`, a value out of range, no part to export |
| 2 | The command or its options are wrong | An unknown option, a part that does not exist, an unknown error code |
| 3 | A file could not be read or written | No such script, the output file exists, a full disk |
| 4 | A limit or an interruption ended the build | The time limit, too many steps, Ctrl-C |
| 101 | The engine has a bug | Please report it |

If a script both has errors and passes a limit, the code is 4, because the report is not complete.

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
  [PAGE]  The page to print; both if it is left out [possible values: cheat-sheet, reference]

Options:
      --json  Print the pages as JSON
  -h, --help  Print help
```

## Limits

The time limit counts from the moment the script is read and includes drawing or exporting. The build stops at it by itself, except inside a step that cannot be interrupted, such as turning a huge number into text. For that case the process ends at most about a second after the limit, with code 4 and without a file. Ctrl-C works in the same way.

The memory limit covers the geometry, by an estimate from its size. The script itself has at most 128 MiB for its values, or the limit if that is less.

**The limits are not a security boundary.** They stop mistakes, and they do not cover this:

- Memory is counted, not capped. One step can allocate more before the next check, until the operating system refuses or ends the process. The time limit does not help if that takes less time.
- If the operating system ends the process, or the process runs out of stack, the exit code is one of the operating system and not in the table above.
- A process that is killed while it writes can leave a file named `.mihengir-….tmp`.
- Reading the script and writing the file have no time limit. A slow network disk can hold up both.

To run the scripts of people you do not trust, use a container or a similar sandbox with its own limits for memory, time and files.
