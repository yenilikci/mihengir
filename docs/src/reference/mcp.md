# MCP server

`mihengir mcp` gives a language model the engine as two tools, through the [Model Context Protocol](https://modelcontextprotocol.io). The client starts the program and talks to it over the standard input and output. Most clients take an entry like this one:

```json
{
  "mcpServers": {
    "mihengir": { "command": "mihengir", "args": ["mcp"] }
  }
}
```

The server reads and writes no files. A model that wants to keep a script or a mesh writes it with the tools of its client, or runs [`mihengir export`](cli.md#export).

## A session

Each connection has one session, which keeps the last script, the values of its parameters and the geometry. So a model sends the script once and then only what changes. Calls run one after the other, in the order in which they arrive.

A script that was sent stays the script of the session also if its build failed, was cancelled or met a limit. A build with only `params` then builds that script again. The line `source` of each report names the build that the script came with.

## build

<!-- tool: build -->
Build a script and report on its parts: validity, size, volume, mass, checks and errors.

| Argument | Type | Meaning |
|---|---|---|
| `params` | object | Values by name of param(), like "60mm", "45deg" or 6. null is the default. Others keep their value unless source is sent. |
| `source` | string | The whole script. Leave it out to build the last one again with other params. |
<!-- end -->

The result has the report as text and the same content as structured data. The fields are those of `mihengir build --json`.

A script with mistakes is a normal result: its report says `failed`, has `"ok": false` and names the mistakes. The result has `isError` only if the tool could not do its work: the arguments are wrong, a value does not fit the parameter, there is no script yet, a limit ended the build, or the engine has a bug.

## view

<!-- tool: view -->
Draw one part of the last build as a PNG image.

| Argument | Type | Meaning |
|---|---|---|
| `from` | string | The side that faces the camera. One of `"iso"`, `"front"`, `"back"`, `"left"`, `"right"`, `"top"`, `"bottom"`. `"iso"` by default. |
| `part` | string | The name of the part. Needed if the script has several. |
| `size` | integer | Width and height in pixels. From 64 to 1024. `512` by default. |
<!-- end -->

The result is the image and a line that says which build it shows. A part can also be shown if an expectation of its build failed; the line then says that the build is not ok. After values that were refused, the view shows the build before them.

## Resources

| Address | Content |
|---|---|
| `mihengir://docs/cheat-sheet` | The [cheat sheet](cheat-sheet.md) |
| `mihengir://docs/reference` | The [builtins](builtins.md) |
| `mihengir://codes/CODE` | The page of one error code, such as `mihengir://codes/E_EMPTY_BODY` |

## Limits

`--time-limit` and `--memory-limit` hold for each call and have the meaning that [they have for the other commands](cli.md#limits). A model cannot change them.

The building happens in a second process. If a step cannot be interrupted, that process ends about a second after the time limit or the cancellation, and the next call starts a new one. The session is lost then, and the result says so: the next build needs the whole source again, and the numbers of the builds start anew. The same holds after a crash.

A client that asks for progress hears once a second how long the call has been working. Nobody can tell how much is left, so there is no total.

When the client closes the connection, the server finishes what it can in five seconds and ends, and the second process ends with it.

As with the other commands, the limits are no protection against scripts that mean harm. Run the server in a sandbox if the model reads texts that you do not trust.
