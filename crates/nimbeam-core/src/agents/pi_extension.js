const free = ["read", "grep", "find", "ls", "codemode", "tool_search"];

export default function (pi) {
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
