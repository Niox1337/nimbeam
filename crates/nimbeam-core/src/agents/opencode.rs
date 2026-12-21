use crate::*;

pub(crate) const OPENCODE_LOGO: &str = r#"<svg viewBox="0 0 16 16"><path fill="currentColor" fill-rule="evenodd" d="M13 14H3V2H13V14ZM10.5 4.4H5.5V11.6H10.5V4.4Z"/></svg>"#;

pub(crate) fn opencode_profile() -> Profile {
    Profile {
        label: "OpenCode",
        program: "opencode",
        logo: OPENCODE_LOGO,
        edit_modes: &["build"],
        read_modes: &["plan"],
        sign_in: &["auth", "login"],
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
