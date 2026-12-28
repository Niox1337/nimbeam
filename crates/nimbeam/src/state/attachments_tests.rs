use super::test_helper::*;
use super::*;
#[test]
fn line_references_stay_text_and_only_advertised_acp_images_replace_attachment_paths() -> Result {
    let tmp = TempDir::new()?;
    let dir = &tmp.0;
    let mut c = Composer::default();
    c.mentions.files = vec!["src/example".into()];
    c.insert("@exam#20-45");
    c.insert_mention(0);
    assert_eq!(c.text(), "@src/example#20-45 ");
    let mut f = FilePanel {
        folder: "/work".into(),
        path: "/work/a b".into(),
        ..Default::default()
    };
    f.doc.sel.anchor.row = 2;
    reference_lines(&mut c, &f);
    assert_eq!(c.text(), "@src/example#20-45 @\"a b\"#1-2 ");
    let png = [
        137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 2, 0, 0, 0, 1, 8, 2,
        0, 0, 0, 123, 64, 232, 221, 0, 0, 0, 13, 73, 68, 65, 84, 120, 156, 99, 248, 207, 0, 4, 255,
        1, 7, 0, 1, 255, 226, 35, 158, 89, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96, 130,
    ];
    fs::write(format!("{dir}/image"), png)?;
    fs::write(format!("{dir}/fake.png"), "text")?;
    fs::File::create(format!("{dir}/large"))?.set_len(10485761)?;
    c.add_files(["image", "fake.png", "missing", "large"].map(|name| format!("{dir}/{name}")));
    let mut g = Stage::default();
    let setup = Setup {
        folder: "/work".into(),
        conductor: Agent::OpenCode,
        ..Default::default()
    };
    g.available.push(setup.lead());
    assert!(
        g.submit(None, c.prompt(), setup.clone(), 1, false)
            .is_some()
    );
    assert!(g.jobs[0].prompt.contains(&c.prompt().request()));
    let session = r#"{"id":2,"result":{"sessionId":"s"}}"#;
    let mut plain = g.jobs[0].clone();
    let sent = nimbeam_core::decode(&mut plain, session);
    let text = serde_json::to_string(&c.prompt().request())?;
    assert!(matches!(&sent[1], nimbeam_core::Event::Send(line) if line.contains(&text)));
    let j = &mut g.jobs[0];
    nimbeam_core::decode(
        j,
        r#"{"id":1,"result":{"agentCapabilities":{"promptCapabilities":{"image":true}}}}"#,
    );
    nimbeam_core::decode(j, session);
    let input = j.preparing.take().expect("image prompt");
    let wire: serde_json::Value = serde_json::from_slice(&encode_images(input))?;
    let blocks = wire["params"]["prompt"].as_array().expect("prompt");
    assert_eq!(blocks.len(), 3);
    assert_eq!(
        blocks[0]["text"],
        format!(
            "{}\n{dir}/fake.png\n{dir}/missing\n{dir}/large",
            c.text().trim()
        )
    );
    assert_eq!(blocks[1]["text"], format!("Image {dir}/image"));
    assert_eq!(blocks[2]["mimeType"], "image/png");
    assert_eq!(
        blocks[2]["data"],
        "iVBORw0KGgoAAAANSUhEUgAAAAIAAAABCAIAAAB7QOjdAAAADUlEQVR4nGP4zwAE/wEHAAH/4iOeWQAAAABJRU5ErkJggg=="
    );
    Ok(())
}
