use crate::*;

pub(crate) fn qwen_profile() -> Profile {
    Profile {
        label: "Qwen",
        program: "qwen",
        install: "https://qwenlm.github.io/qwen-code-docs/en/users/quickstart/",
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
