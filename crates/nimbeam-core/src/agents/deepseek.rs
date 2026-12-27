use crate::*;

pub(crate) fn deepseek_profile() -> Profile {
    Profile {
        label: "DeepSeek",
        program: "dsh",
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

#[cfg(windows)]
pub(crate) fn deepseek_node(
    path: &str,
    args: Vec<String>,
) -> std::io::Result<std::process::Command> {
    use std::{io, path::Path, process::Command};
    let invalid = || io::Error::new(io::ErrorKind::InvalidInput, path.to_owned());
    let dir = Path::new(path).parent().ok_or_else(invalid)?;
    let script = dir.join("node_modules/@deepseek-ai/dsh/lib/bin.js");
    let node = locate("node").ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "node.exe"))?;
    let batch = node
        .trim_end_matches([' ', '.'])
        .rsplit_once('.')
        .is_some_and(|(_, ext)| ext.eq_ignore_ascii_case("bat") || ext.eq_ignore_ascii_case("cmd"));
    if !Path::new(&node).is_absolute() || batch || !script.try_exists()? {
        return Err(invalid());
    }
    let mut cmd = Command::new(node);
    cmd.arg(script).args(args);
    Ok(cmd)
}
