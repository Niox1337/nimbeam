use crate::*;

pub(crate) fn qwen_profile() -> Profile {
    Profile {
        label: "Qwen",
        program: "qwen",
        install: "https://qwenlm.github.io/qwen-code-docs/en/users/quickstart/",
        installer: [
            "curl -fsSL https://qwen-code-assets.oss-cn-hangzhou.aliyuncs.com/installation/install-qwen-standalone.sh | bash",
            "powershell -ExecutionPolicy ByPass -c \"irm https://qwen-code-assets.oss-cn-hangzhou.aliyuncs.com/installation/install-qwen-standalone.ps1 | iex\"",
        ],
        apps: &[],
        edit_modes: &["auto-edit"],
        read_modes: &[],
        sign_in: &[],
        sign_in_word: "/auth",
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
