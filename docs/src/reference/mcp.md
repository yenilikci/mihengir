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

A script whose build failed stays the script of the session, and a build with only `params` builds it again. The line `source` of each report names the build that the script came with.

A build that the session did not take over is different. If its call brought a script and was refused, because the arguments were wrong, a value did not fit or the request could not be read, the session has no valid script. The same holds after any build that was cancelled, with a `source` or only with `params`, also if it was cancelled after its end. Until a whole source is taken over, a build with only `params` and a `view` are then refused with "send the whole source again, with its params". So the result of an older script or of older values never looks like that of newer ones.

The script can also be in a wrong place, such as another argument or a call of a tool that does not exist. So in any call that ends with an error, a text with a line break or a `(` counts as a script. Other calls that are refused change nothing.

There is one known gap: if a request cannot be read and its script is not in `source`, it gets an error, but the session keeps the earlier script.

## build

<!-- tool: build -->
Build a script and report on its parts: validity, size, volume, mass, checks and errors.

| Argument | Type | Meaning |
|---|---|---|
| `params` | object | Values by name of param(), like "60mm", "45deg" or 6. null is the default. Others keep their value unless source is sent. |
| `source` | string | The whole script. Leave it out to build the last one again with other params. |
<!-- end -->

The result has the report as text and the same content as structured data. The fields are those of `mihengir build --json`, and `left_out`.

A model has to read the whole answer, so its length is limited. The text has at most 4000 characters of what the script prints and 6000 of each other section, with at most 500 in a line. The structured content has at most 30,000 characters. Where something is cut, the text says how much, and `left_out` counts the missing entries of each list. If not all mistakes fit, what ended the script comes first, then the errors, then failed expectations, then warnings. The command line always shows everything.

A build without arguments builds nothing. It answers with an error and the [cheat sheet](cheat-sheet.md), because in some clients a model cannot read resources. To build the last script again, send `"params": {}`.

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
| `mihengir://codes/{code}` | The page of one error code, such as `mihengir://codes/E_EMPTY_BODY`. It is a resource template, so the list of resources does not name each code. |

## Limits

`--time-limit` and `--memory-limit` hold for each call and have the meaning that [they have for the other commands](cli.md#limits). A model cannot change them.

A message can have 16 MiB. A longer request gets an error that names this limit. The server speaks every version of the protocol that its library knows except 2025-03-26, the only one in which a message can hold several requests. A client that asks for that version is offered 2024-11-05.

The building happens in a second process. If a step cannot be interrupted, that process ends about a second after the time limit or the cancellation, and the next call starts a new one. The session is lost then, and the result says so: the next build needs the whole source again, and the numbers of the builds start anew. The same holds after a crash.

A client that asks for progress hears once a second how long the call has been working. Nobody can tell how much is left, so there is no total.

When the client closes the connection, the server finishes what it can in five seconds and ends, and the second process ends with it.

As with the other commands, the limits are no protection against scripts that mean harm. Run the server in a sandbox if the model reads texts that you do not trust.
