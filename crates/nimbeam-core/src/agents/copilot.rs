use crate::*;

pub(crate) fn copilot_profile() -> Profile {
    Profile {
        label: "Copilot",
        program: "copilot",
        install: "https://docs.github.com/en/copilot/how-tos/copilot-cli/set-up-copilot-cli/install-copilot-cli",
        installer: [
            "curl -fsSL https://gh.io/copilot-install | bash",
            "winget install GitHub.Copilot",
        ],
        apps: &[],
        edit_modes: &[],
        read_modes: &["https://agentclientprotocol.com/protocol/session-modes#plan"],
        sign_in: &["login"],
        sign_in_word: "",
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
