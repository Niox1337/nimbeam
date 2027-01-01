# Reads an issue and returns its type and labels.

# Latin words stand alone, the other ones may be part of a sentence without spaces.
def hits($words; $parts):
    [match("(?<![a-z])(\($words))(?![a-z])|\($parts)"; "gi").string | ascii_downcase] | unique | length;

(.title // "") as $title
| ((.body // "") | gsub("\r"; "")) as $all
# The answers about the system, the agent and the log say little about the subject.
| ($all
    | sub("\n### (Version and system|Agent|Log|Help)\n(.|\n)*$"; "")
    | gsub("```(.|\n)*?```"; " ")
    | gsub("https?://[^ )\n]+"; " ")) as $body
| {
    "area: agents": [
        "agents?|claude|gemini|copilot|grok|kimi|qwen|pi|acp|mcp|models?|accounts?|usage|quota|balance|tokens?|permissions?|approvals?|api key",
        "codex|opencode|deepseek|antigravity|智能体|模型|账号|额度|用量|余额|权限|审批|密钥|登录"],
    "area: interface": [
        "window|themes?|fonts?|colou?rs?|icons?|scroll(ing|s)?|wheel|shortcuts?|hotkeys?|buttons?|sidebar|layout|dark mode|translations?|language|interface|ui|ime",
        "窗口|主题|字体|颜色|图标|滚动|滚轮|快捷键|按钮|侧边栏|布局|深色|浅色|翻译|语言|界面|输入法"],
    "area: connections": [
        "ssh|wsl2?|hosts?|remote|phones?|android|iphone|ios|relay|proxy|pair(ing|ed)?|devices?|tailscale",
        "远程|手机|主机|中转|代理|配对|断线|重连|设备"],
    "area: workflows": [
        "workflows?|orchestra|routines?|schedules?d?|parallel",
        "工作流|乐团|例行任务|定时|并行"],
    "area: files": [
        "git|diffs?|commits?|branch(es)?|worktrees?|merge|editor|terminals?|files?|folders?",
        "提交|分支|合并|编辑器|终端|文件|差异"]
  } as $areas
| ($areas | to_entries | map({
    name: .key,
    score: (.value as [$words, $parts] | 3 * ($title | hits($words; $parts)) + ($body | hits($words; $parts)))
  }) | sort_by(-.score)) as $scores
| ($scores[0].score) as $best
| {
    type: (
        if .type then null
        elif $all | test("^### What happens") then "Bug"
        elif $all | test("^### What is missing") then "Feature"
        elif $title | hits("bug|fix|crash(es|ed)?|fail(s|ed|ure)?|broken|error|freez(e|es|ing)|hangs?|cannot|can't|doesn't|does not|not working|wrong|missing|not found"; "崩溃|闪退|失败|报错|错误|无法|不能|卡死|冻结|无效|失效|异常") > 0 then "Bug"
        elif $title | hits("feat|feature|add|support|allow|option|please|would like|can|could"; "希望|支持|建议|增加|添加|新增|能否|可否") > 0 then "Feature"
        else null end),
    labels: (
        [$scores[] | select(.score >= 3 and .score * 2 > $best) | .name][:2]
        + [if $title | hits("slow|lag(s|gy)?|memory|cpu|performance"; "卡顿|内存|占用|性能|太慢|很慢") > 0 then "performance" else empty end]
        + [if $title | hits("accessibility|screen readers?|voiceover|nvda"; "无障碍|旁白|读屏") > 0 then "accessibility" else empty end]
        + [if $title | hits("docs?|documentation|readme"; "文档") > 0 then "docs" else empty end]
        + [if $title | hits("macos|mac|finder"; "访达") > 0 then "os: macos" else empty end]
        + [if $title | hits("windows|wsl2?|powershell"; "资源管理器") > 0 then "os: windows" else empty end]
        + [if $title | hits("linux|ubuntu|debian|fedora|wayland|x11|appimage"; "麒麟") > 0 then "os: linux" else empty end]
        + [if $title | hits("android|iphone|ios|phones?"; "手机") > 0 then "os: phone" else empty end]
        + [if .labels == [] then "needs triage" else empty end])
  }
