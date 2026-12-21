use crate::*;

pub(crate) const TRAE_LOGO: &str = r##"<svg viewBox="0 0 24 24"><path fill="#32F08C" d="M24 20.541H3.428v-3.426H0V3.4h24V20.54zM3.428 17.115h17.144V6.827H3.428v10.288zm8.573-5.196l-2.425 2.424-2.424-2.424 2.424-2.424 2.425 2.424zm6.857-.001l-2.424 2.423-2.425-2.423 2.425-2.425 2.424 2.425z"/></svg>"##;

pub(crate) fn trae_profile() -> Profile {
    Profile {
        label: "TRAE",
        program: "traecli",
        logo: TRAE_LOGO,
        edit_modes: &[],
        read_modes: &["plan"],
        sign_in: &[],
        sign_in_word: "/login",
        signed_in: &[],
        sign_out: &[],
        account_var: "",
        token_vars: &[],
        arguments: |_| vec!["acp".into(), "serve".into()],
        opening: acp_opening,
        reply: acp_reply,
        decode: decode_acp,
    }
}
