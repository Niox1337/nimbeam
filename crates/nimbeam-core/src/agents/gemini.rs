use crate::*;

pub(crate) fn gemini_profile() -> Profile {
    Profile {
        label: "Gemini",
        program: "gemini",
        install: "https://github.com/google-gemini/gemini-cli",
        installer: [
            "npm install -g @google/gemini-cli",
            "npm install -g @google/gemini-cli",
        ],
        apps: &[],
        edit_modes: &["autoEdit", "auto_edit"],
        read_modes: &["plan"],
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
