use crate::*;

pub(crate) fn deepseek_profile() -> Profile {
    Profile {
        label: "DeepSeek",
        program: "dsh",
        install: "https://github.com/deepseek-ai/deepseek-harness",
        installer: [
            "npm install -g @deepseek-ai/dsh",
            "npm install -g @deepseek-ai/dsh",
        ],
        apps: &["DeepSeek Harness"],
        edit_modes: &[],
        read_modes: &[],
        sign_in: &["web"],
        sign_in_word: "",
        signed_in: &[],
        sign_out: &[],
        account_var: "",
        token_vars: &[],
        arguments: |_| vec!["--profile".into(), "acp".into()],
        opening: acp_opening,
        reply: acp_reply,
        decode: decode_acp,
    }
}
