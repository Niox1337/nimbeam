#![cfg(unix)]
use nimbeam_core::*;
use std::{fs, os::unix::fs::PermissionsExt, thread, time::Duration};

/// Loses the first request to use a reset, answers the next one and writes both to a file.
const CODEX: &str = r#"#!/bin/sh
cd "${0%/*}"
while read -r line; do
  case $line in
  *'"id":1,'*) echo '{"id":1,"result":{}}' ;;
  *account/read*) echo '{"id":3,"result":{"account":{"type":"chatgpt"}}}' ;;
  *consume*)
    echo "$line" >>used
    [ -e lost ] || { : >lost; exit; }
    : >reset
    echo '{"id":4,"result":{"outcome":"reset"}}' ;;
  *rateLimits/read*)
    if [ -e reset ]; then used=0 saved='{"availableCount":1,"credits":[{"id":"late","status":"available","expiresAt":2000}]}'
    else used=90 saved='{"availableCount":2,"credits":[{"id":"late","status":"available","expiresAt":2000},{"id":"soon","status":"available","expiresAt":1000}]}'; fi
    echo '{"id":2,"result":{"rateLimits":{"primary":{"usedPercent":'$used',"windowDurationMins":10080,"resetsAt":900}},"rateLimitResetCredits":'$saved'}}' ;;
  esac
done
"#;

#[test]
fn a_lost_answer_never_uses_a_second_reset() {
    let dir = concat!(env!("CARGO_TARGET_TMPDIR"), "/resets");
    let _ = fs::remove_dir_all(dir);
    fs::create_dir_all(dir).unwrap();
    let program = format!("{dir}/codex");
    fs::write(&program, CODEX).unwrap();
    fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
    let path = format!("{dir}:/usr/bin:/bin");
    let m = Member {
        agent: Agent::Codex,
        account: 0,
    };
    let mut g = Stage::default();
    let wake = Wake::new(std::sync::Arc::new(|| ()), 0);
    let finish = |g: &mut Stage| {
        let mut probes = Vec::new();
        with_path(Some(&path), || {
            for _ in 0..1000 {
                read_usage(g, &mut probes, 0, &wake);
                if probes.is_empty() {
                    return;
                }
                thread::sleep(Duration::from_millis(10));
            }
            panic!("no answer")
        })
    };
    g.usage.request(m);
    finish(&mut g);
    let saved = g.usage.allowance(m).data.resets.unwrap();
    assert!(saved.count == 2 && saved.list[0].id == "soon");

    g.usage.use_reset(m);
    g.usage.use_reset(m);
    finish(&mut g);
    assert!(g.usage.attempts[&m.key()].note.is_some());

    g.usage.use_reset(m);
    finish(&mut g);
    let data = g.usage.allowance(m).data;
    assert!(g.usage.attempts.is_empty() && data.tightest("") == Some(0));
    assert_eq!(data.resets.as_ref().unwrap().count, 1);
    let used = fs::read_to_string(format!("{dir}/used")).unwrap();
    let requests: Vec<_> = used.lines().collect();
    assert!(requests.len() == 2 && requests[0] == requests[1]);
    assert!(requests[0].contains(r#""creditId":"soon""#));

    g.usage.use_reset(m);
    assert!(g.usage.attempts.is_empty());
}
