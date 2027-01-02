use crate::*;

pub(crate) fn grok_profile() -> Profile {
    Profile {
        label: "Grok",
        program: "grok",
        install: "https://docs.x.ai/build/overview",
        installer: [
            "curl -fsSL https://x.ai/cli/unified/install.sh | bash",
            "powershell -ExecutionPolicy ByPass -c \"irm https://x.ai/cli/unified/install.ps1 | iex\"",
        ],
        apps: &[],
        edit_modes: &[],
        read_modes: &["ask"],
        sign_in: &["login"],
        sign_in_word: "",
        signed_in: &[],
        sign_out: &[],
        account_var: "",
        token_vars: &[],
        arguments: |_| vec!["--no-auto-update".into(), "agent".into(), "stdio".into()],
        opening: acp_opening,
        reply: acp_reply,
        decode: decode_acp,
    }
}
