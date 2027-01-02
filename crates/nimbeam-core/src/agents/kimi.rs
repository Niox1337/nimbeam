use crate::*;

pub(crate) fn kimi_profile() -> Profile {
    Profile {
        label: "Kimi",
        program: "kimi",
        install: "https://www.kimi.com/code/docs/en/kimi-code-cli/guides/getting-started.html",
        installer: [
            "curl -fsSL https://code.kimi.ai/kimi-code/install.sh | bash",
            "powershell -ExecutionPolicy ByPass -c \"irm https://code.kimi.ai/kimi-code/install.ps1 | iex\"",
        ],
        apps: &["Kimi"],
        edit_modes: &[],
        read_modes: &[],
        sign_in: &["login"],
        sign_in_word: "",
        signed_in: &[],
        sign_out: &[],
        account_var: "",
        token_vars: &[],
        arguments: |_| vec!["acp".into()],
        opening: acp_opening,
        reply: acp_reply,
        decode: decode_acp,
    }
}
