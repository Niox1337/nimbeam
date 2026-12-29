import { connect } from "node:net";

const tools = "TOOLS";
const free = ["read", "grep", "find", "ls", "codemode", "tool_search"];

// Passes one call to Nimbeam, which asks the user before it starts or changes anything.
function call(token, port, tool, args, signal) {
  return new Promise((resolve, reject) => {
    const socket = connect(port, "127.0.0.1");
    const abort = () => socket.destroy();
    let text = "";
    socket.setEncoding("utf8");
    socket.on("connect", () =>
      socket.write(`${JSON.stringify({ token, tool, arguments: args })}\n`),
    );
    socket.on("data", (part) => (text += part));
    socket.on("error", () => {});
    socket.on("close", () => {
      signal?.removeEventListener("abort", abort);
      let answer = { text: "Nimbeam could not be reached.", error: true };
      try {
        answer = JSON.parse(text);
      } catch {}
      if (answer.error) reject(new Error(answer.text));
      else {
        const content = [{ type: "text", text: answer.text }];
        if (answer.picture)
          content.push({ type: "image", mimeType: "image/jpeg", data: answer.picture });
        resolve({ content, details: {} });
      }
    });
    signal?.addEventListener("abort", abort);
    if (signal?.aborted) abort();
  });
}

export default function (pi) {
  const [port, token] = (process.env.NIMBEAM_SERVICES ?? "").split(":");
  if (token) {
    for (const { name, description, parameters } of tools) {
      const tool = name.replace("nimbeam_", "");
      pi.registerTool({
        name,
        description,
        parameters,
        label: tool,
        execute: (_id, args, signal) => call(token, Number(port), tool, args, signal),
      });
      free.push(name);
    }
  }
  pi.on("tool_call", async (event, ctx) => {
    if (free.includes(event.toolName)) return undefined;
    const allowed = await ctx.ui.confirm(
      `nimbeam:${event.toolName}`,
      JSON.stringify(event.input),
    );
    return allowed
      ? undefined
      : { block: true, reason: "The user declined this tool call." };
  });
  for (const name of ["session_start", "agent_settled"]) {
    pi.on(name, (_event, ctx) => {
      const plan = ctx.model && ctx.modelRegistry.isUsingOAuth?.(ctx.model);
      ctx.ui.setStatus("nimbeam:billing", plan ? "subscription" : undefined);
    });
  }
}
