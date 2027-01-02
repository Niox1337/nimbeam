use crate::*;

pub(crate) fn workbuddy_profile() -> Profile {
    Profile {
        label: "WorkBuddy",
        program: "codebuddy",
        install: "https://www.workbuddy.ai/docs/cli/installation",
        installer: [
            "curl -fsSL https://www.codebuddy.cn/cli/install.sh | bash",
            "powershell -ExecutionPolicy ByPass -c \"irm https://www.codebuddy.cn/cli/install.ps1 | iex\"",
        ],
        apps: &["WorkBuddy", "CodeBuddy"],
        edit_modes: &["acceptEdits"],
        read_modes: &[],
        sign_in: &[],
        sign_in_word: "/login",
        signed_in: &[],
        sign_out: &[],
        account_var: "",
        token_vars: &[],
        arguments: |_| vec!["--acp".into()],
        opening: acp_opening,
        reply: acp_reply,
        decode: decode_acp,
    }
}
