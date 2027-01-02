use crate::*;

pub(crate) fn minimax_profile() -> Profile {
    Profile {
        label: "MiniMax",
        program: "mcode",
        install: "https://agent.minimax.io/docs/cli/quick-start",
        installer: [
            "curl -fsSL https://filecdn.minimax.chat/public/install.sh | bash",
            "powershell -ExecutionPolicy ByPass -c \"irm https://filecdn.minimax.chat/public/install.ps1 | iex\"",
        ],
        apps: &["MiniMax Code"],
        edit_modes: &[],
        read_modes: &[],
        sign_in: &[],
        sign_in_word: "/login",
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
