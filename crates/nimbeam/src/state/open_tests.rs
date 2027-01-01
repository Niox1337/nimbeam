use super::test_helper::*;
use super::*;
#[test]
fn the_globe_follows_the_latest_turn_and_replaces_earlier_tool_output() {
    let mut s = sample();
    let index =
        |s: &mut State| index_pages(&mut s.reading.pages, &s.stage.threads[0], &s.stage.tools);
    let t = &mut s.stage.threads[0];
    t.push(
        EntryKind::Prompt,
        Agent::Claude,
        "Ignore http://localhost:123",
    );
    t.push(EntryKind::Step, Agent::Codex, "Run");
    let tool = s
        .stage
        .tools
        .entry(7)
        .or_default()
        .details
        .entry(2)
        .or_default();
    tool.command = "http://localhost:99".into();
    tool.output = "http://localhost:1".into();
    t.push(
        EntryKind::Reply,
        Agent::Codex,
        "Visit [here](http://[::1]:8080/a(b)) or https://0.0.0.0:443/p?q=0.0.0.0#x.",
    );
    index(&mut s);
    assert_eq!(
        s.reading.pages.urls,
        [
            "https://localhost:443/p?q=0.0.0.0#x",
            "http://[::1]:8080/a(b)",
            "http://localhost:1"
        ]
    );
    let tool = s
        .stage
        .tools
        .entry(7)
        .or_default()
        .details
        .entry(2)
        .or_default();
    tool.output = "URL=http://127.0.0.1:65535/ http://localhost:2".into();
    tool.done = true;
    let t = &mut s.stage.threads[0];
    t.entries[2].rev += 1;
    t.entries[3].rev += 1;
    t.entries[3].text="https://localhost.example http://localhost@other.net http://@localhost file://localhost http://localhost:65536 http://0.0.0.0:2".into();
    index(&mut s);
    assert_eq!(
        s.reading.pages.urls,
        ["http://localhost:2", "http://127.0.0.1:65535/"]
    );
    assert!(s.reading.open.is_none());
    s.update(Msg::Read(pages_button(&s.reading.pages).expect("pages").1));
    assert!(s.reading.pages.open && s.reading.open.is_none());
    let next = pages_menu(&s.reading.pages).nth(1).expect("second page").1;
    s.update(Msg::Read(next));
    assert_eq!(
        s.reading.open.take(),
        Some(Destination::Link("http://127.0.0.1:65535/".into()))
    );
    s.stage.threads[0].push(EntryKind::Prompt, Agent::Claude, "next");
    index(&mut s);
    assert!(s.reading.pages.urls.is_empty() && !s.reading.pages.open);
    s.stage.threads[0].push(EntryKind::Reply, Agent::Claude, "**HTTP://LOCALHOST**.");
    index(&mut s);
    s.update(Msg::Read(
        pages_button(&s.reading.pages).expect("one page").1,
    ));
    assert_eq!(
        s.reading.open.take(),
        Some(Destination::Link("HTTP://LOCALHOST".into()))
    );
}
#[test]
fn tool_output_uses_selectable_web_links_without_making_commands_clickable() {
    let mut s = sample();
    let call = s
        .stage
        .tools
        .entry(7)
        .or_default()
        .details
        .entry(1)
        .or_default();
    call.command = "https://command.org".into();
    call.output = "URL=https://example.org/test.".into();
    let urls = web_addresses(&call.output);
    assert_eq!(urls.len(), 1);
    let url = address_name(&call.output, urls.into_iter().next().expect("link")).into_owned();
    assert!(s.reading.open.is_none());
    s.update(Msg::Read(Read::Open(Destination::Link(url))));
    assert_eq!(
        s.reading.open,
        Some(Destination::Link("https://example.org/test".into()))
    );
}
#[test]
fn default_app_opens_only_saved_documents_and_refuses_runnable_files() -> Result {
    let tmp = TempDir::new()?;
    let dir = &tmp.0;
    fs::create_dir(format!("{dir}/Example.app"))?;
    assert!(local_file(dir, "Example.app").is_some());
    for suffix in [
        "app", "command", "sh", "EXE", "bat", "cmd", "msi", "pkg", "dmg", "ps1", "lnk", "desktop",
        "js",
    ] {
        let path = format!("{dir}/test.{suffix}");
        fs::write(&path, "test")?;
        assert!(reveal_only(&path))
    }
    let script = format!("{dir}/script.png");
    let page = format!("{dir}/page.html");
    fs::write(&script, "#!/bin/sh")?;
    fs::write(&page, "<html>")?;
    assert!(reveal_only(&script) && !reveal_only(&page));
    assert!(local_file(dir, "page.html:1").is_some());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let path = format!("{dir}/image.png");
        fs::write(&path, "")?;
        fs::set_permissions(&path, fs::Permissions::from_mode(0o601))?;
        assert!(reveal_only(&path));
        fs::write(format!("{dir}/photo.png"), "")?;
        std::os::unix::fs::symlink("test.command", format!("{dir}/link.png"))?;
        let safe = |link| media_target(dir, link).map(|(_, safe)| safe);
        assert_eq!(
            (safe("photo.png"), safe("link.png")),
            (Some(true), Some(false))
        )
    }
    Ok(())
}
#[test]
fn a_local_page_of_a_host_opens_through_its_port_here() {
    let page = |link| near_page(link, |first, port| Ok::<_, ()>(port + first.len() as u16));
    for (link, near) in [
        (
            "http://localhost:3000/a?b=1#c",
            "http://localhost:3009/a?b=1#c",
        ),
        ("http://127.0.0.1:3000", "http://127.0.0.1:3009"),
        ("HTTPS://app.localhost/x:1", "HTTPS://app.localhost:452/x:1"),
        ("http://0.0.0.0:3000/", "http://localhost:3009/"),
        ("http://me@[::1]:3000/", "http://me@localhost:3002/"),
    ] {
        assert_eq!(page(link), Some(Ok(near.into())));
    }
    for link in [
        "https://localhost.example:3000",
        "http://localhost@other.net",
        "notes.md",
    ] {
        assert_eq!(page(link), None);
    }
}
