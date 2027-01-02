use crate::*;

pub(crate) fn qoder_profile() -> Profile {
    Profile {
        label: "Qoder",
        program: "qodercli",
        install: "https://docs.qoder.com/cli/installation",
        installer: [
            "curl -fsSL https://qoder.com/install | bash",
            "powershell -ExecutionPolicy ByPass -c \"irm https://qoder.com/install.ps1 | iex\"",
        ],
        apps: &["Qoder"],
        edit_modes: &["accept_edits", "acceptEdits"],
        read_modes: &["plan"],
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
