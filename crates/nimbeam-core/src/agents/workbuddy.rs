use crate::*;

pub(crate) fn workbuddy_profile() -> Profile {
    Profile {
        label: "WorkBuddy",
        program: "codebuddy",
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
