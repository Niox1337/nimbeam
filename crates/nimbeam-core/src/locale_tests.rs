use crate::{test_dir::*, *};
use nimbeam_locale::Catalogue;
use serde_json::json;

#[test]
fn an_agent_changes_a_language_only_with_texts_that_fit() {
    let temp = TempDir::new().unwrap();
    let data = temp.0.as_str();
    let all = Catalogue::new();
    let named = all.all().find(|t| t.contains('{')).unwrap();
    let change = |texts| json!({"ja": {"name": "日本語", "texts": texts}});
    let first = translate(data, &change(json!({"Cancel": "中止"}))).unwrap();
    assert!(!first.whole);
    save_language(data, "ja", &first.language).unwrap();
    assert!(!first.language.missing(&all).contains(&"Cancel".to_owned()));
    assert!(translate(data, &json!({"ja": {}})).unwrap().whole);

    for (texts, reason) in [
        (json!({"No such text": "x"}), "is not a text"),
        (json!({named: "x"}), "names in braces"),
        (json!({"Cancel": "x\u{202e}y"}), "cannot show"),
        (json!({"Cancel": "x".repeat(200)}), "too long"),
        (json!(["Cancel"]), "only a name, words and texts"),
    ] {
        let why = translate(data, &change(texts)).unwrap_err();
        assert!(why.contains(reason), "{why}");
    }
    assert!(translate(data, &json!({"../config": {"name": "x"}})).is_err());
    let mixed = change(json!({"Cancel": "中止", "Send": "x".repeat(200)}));
    let work = translate(data, &mixed).unwrap();
    assert!(work.language.texts.contains_key("Cancel") && translated(&work).contains("too long"));

    // A file that cannot be read does not take the language away.
    assert_eq!(use_language(data, "ja"), None);
    std::fs::write(language_file(data, "ja"), "{").unwrap();
    assert!(use_language(data, "ja").is_some());
    assert_eq!(nimbeam_locale::tr("Cancel"), "中止");
    let own = r#"{"name": "x", "texts": {"Cancel": "中止", "Remove {name}": "x"}}"#;
    std::fs::write(language_file(data, "ja"), own).unwrap();
    let problem = use_language(data, "ja").unwrap();
    assert!(problem.contains("Remove {name}"));
    assert_eq!(read_language(data, "ja").unwrap().texts.len(), 2);
    assert_eq!(use_language(data, "en"), None);
}

#[test]
fn the_chinese_of_the_app_is_whole_and_a_file_changes_single_texts() {
    let temp = TempDir::new().unwrap();
    let data = temp.0.as_str();
    let all = Catalogue::new();
    let chinese = read_language(data, "zh-Hans").unwrap();
    assert_eq!(chinese.missing(&all), Vec::<String>::new());
    assert_eq!(chinese.texts.len(), all.all().count());
    let known: Vec<_> = languages(data).into_iter().map(|(id, _)| id).collect();
    assert_eq!(known, ["en", "zh-Hans"]);

    let change = json!({"zh-cn": {"texts": {"Cancel": "算了"}}});
    let work = translate(data, &change).unwrap();
    assert_eq!(work.id, "zh-Hans");
    save_language(data, &work.id, &work.language).unwrap();
    let file = std::fs::read(language_file(data, "zh-Hans")).unwrap();
    let own: Language = serde_json::from_slice(&file).unwrap();
    assert_eq!(own.texts.len(), 1);
    let back = json!({"zh-Hans": {"texts": {"Cancel": ""}}});
    assert_eq!(translate(data, &back).unwrap().language, chinese);

    let system = |tags: &[&str]| {
        nimbeam_locale::system_language(&tags.iter().map(|t| t.to_string()).collect::<Vec<_>>())
    };
    assert_eq!(system(&["fr-FR", "zh-Hans-CN", "en"]), "zh-Hans");
    assert_eq!(system(&["en-GB", "zh-Hans-GB"]), "en");
    assert_eq!(system(&["fr-FR"]), "en");
}
