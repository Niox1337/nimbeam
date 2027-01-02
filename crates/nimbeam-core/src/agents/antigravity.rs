use crate::*;

pub(crate) fn antigravity_profile() -> Profile {
    Profile {
        label: "Antigravity",
        program: "agy",
        install: "https://antigravity.google/docs/getting-started?tab=cli",
        installer: [
            "curl -fsSL https://antigravity.google/cli/install.sh | bash",
            "powershell -ExecutionPolicy ByPass -c \"irm https://antigravity.google/cli/install.ps1 | iex\"",
        ],
        apps: &["Antigravity"],
        edit_modes: &["accept-edits"],
        read_modes: &[],
        sign_in: &["login"],
        sign_in_word: "",
        signed_in: &["login", "--status"],
        sign_out: &[],
        account_var: "",
        token_vars: &[],
        arguments: |_| vec!["acp".into()],
        opening: acp_opening,
        reply: acp_reply,
        decode: decode_acp,
    }
}
