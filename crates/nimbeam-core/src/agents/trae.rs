use crate::*;

pub(crate) fn trae_profile() -> Profile {
    Profile {
        label: "TRAE",
        program: "traecli",
        install: "https://docs.trae.cn/cli_get-started-with-trae-code-cli-2",
        installer: [
            "sh -c \"$(curl -fsSL https://trae.cn/trae-cli/install.sh)\"",
            "powershell -ExecutionPolicy ByPass -c \"irm https://trae.cn/trae-cli/install.ps1 | iex\"",
        ],
        apps: &["Trae", "Trae CN"],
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
