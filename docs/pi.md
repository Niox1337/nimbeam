# Pi extensions

Nimbeam runs your own Pi in its RPC mode. Tools, commands and packages you install with `pi install` work in Nimbeam too. There is no separate plugin format.

## What Nimbeam shows

| In the extension | In Nimbeam |
|---|---|
| `registerTool` | A step. Its text, pictures, other content as JSON, and `details` as JSON below the text |
| `registerCommand` | A command in the list that opens with `/` |
| `sendMessage` with `display: true` | A message in the thread |
| `ctx.ui.notify` | A step: notice, warning or error |
| `ctx.ui.setStatus`, `ctx.ui.setWidget` with lines of text | Lines above the prompt |
| `ctx.ui.select`, `input`, `editor` | A question |
| `ctx.ui.confirm` | An approval. In Bypass mode Nimbeam confirms it |
| `ctx.ui.setEditorText` | Text in the prompt if it is empty |

Pi does not send these in RPC mode: `renderCall`, `renderResult`, message renderers, `ctx.ui.custom`, widgets made of components, headers, footers, themes and shortcuts. Put what the user has to see into `content` or `details`. Long `details` are cut, so keep them small.

Nimbeam asks the user before a tool of an extension runs, unless the mode decides. In read-only mode only the reading tools of Pi and the tools of Nimbeam are on.

## Write one with an agent

1. Open the project in Nimbeam and choose Pi or any other agent.
2. Ask for an extension in `.pi/extensions/NAME.ts` of the project, or in `~/.pi/agent/extensions/NAME.ts` for all projects. Give the agent this page and the [extension guide of Pi](https://github.com/badlogic/pi-mono/blob/main/packages/coding-agent/docs/extensions.md).
3. Send a message in a Pi thread that uses the tool.

Pi skips extensions of a project you have not trusted, and it cannot ask in RPC mode. Start `pi` once in the terminal of the project and use `/trust`.

A small tool to start from:

```ts
import { Type } from "typebox";

export default function (pi) {
  pi.registerTool({
    name: "count_lines",
    label: "Count lines",
    description: "Counts the lines of a text",
    parameters: Type.Object({ text: Type.String() }),
    async execute(_id, { text }) {
      const lines = text.split("\n").length;
      return {
        content: [{ type: "text", text: `${lines} lines` }],
        details: { lines },
      };
    },
  });
}
```

## Find problems

- An error in an extension appears as a step with the name of its file.
- `ctx.ui.notify` shows a value while you test.
- `pi --mode rpc -e ./NAME.ts` in a terminal prints every event that Nimbeam would get. Send it `{"type":"prompt","message":"..."}` on one line.
- Turn single extensions off with `pi config`, or `pi config -l` for the project. In a Pi thread the menu of the agent runs `pi config`.
