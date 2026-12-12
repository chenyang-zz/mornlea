use super::*;

fn persona_config(name: &str, persona: &str) -> String {
    serde_json::json!({"ai": {
        "agentService": {"endpoint":"http://127.0.0.1:8765", "apiKeyEnv":"PATH"},
        "companions": [{"id":"3f2b8c1e-4a5d-4e6f-8a7b-9c0d1e2f3a4b","name":name,"persona":persona}]
    }})
    .to_string()
}

fn effective(config: &RuntimeConfig) -> &str {
    let ai = config.ai().unwrap();
    ai.persona(ai.companions()[0].0)
}

#[test]
fn persona_is_frozen_and_inline_text_wins_even_when_invalid() {
    let home = TempDir::new("persona");
    let paths = ConfigPaths::under(&home.0);
    write_current(&paths, &persona_config("Mira", ""), 0o700, 0o600);
    let dir = paths.current.with_file_name("personas");
    fs::create_dir(&dir).unwrap();
    let file = dir.join("Mira.txt");
    fs::write(&file, "private text\n").unwrap();
    let config = RuntimeConfig::resolve_paths(&paths).unwrap();
    fs::write(&file, "changed").unwrap();
    assert_eq!(effective(&config), "private text\n");
    assert!(!format!("{config:?}").contains("private text"));
    assert_eq!(
        effective(&RuntimeConfig::load(&paths.current).unwrap()),
        "changed"
    );

    for (text, valid) in [
        ("a".repeat(4096), true),
        ("é".repeat(2049), false),
        ("bad\0text".into(), false),
    ] {
        let json = persona_config("Mira", &text);
        fs::write(&paths.current, &json).unwrap();
        let config = RuntimeConfig::load(&paths.current).unwrap();
        assert_eq!(effective(&config), if valid { text.as_str() } else { "" });
        assert_eq!(config.warnings().len(), 1);
        assert!(!format!("{config:?}").contains(&text));
        assert_eq!(fs::read_to_string(&paths.current).unwrap(), json);
    }
}

#[test]
fn persona_files_must_be_bounded_regular_utf8_files_in_the_personas_directory() {
    let home = TempDir::new("persona-files");
    let path = home.0.join("server.json");
    let dir = home.0.join("personas");
    fs::create_dir(&dir).unwrap();
    let outside = home.0.join("secret.txt");
    fs::write(&outside, "outside").unwrap();
    for name in ["../secret", r"..\secret"] {
        fs::write(&path, persona_config(name, "")).unwrap();
        let config = RuntimeConfig::load(&path).unwrap();
        assert_eq!(effective(&config), "");
        assert!(config.warnings().is_empty());
    }
    fs::write(&path, persona_config("Mira", "")).unwrap();
    let file = dir.join("Mira.txt");
    let refused = || {
        let config = RuntimeConfig::load(&path).unwrap();
        assert_eq!(effective(&config), "");
        assert_eq!(config.warnings().len(), 1);
        assert!(
            config.warnings()[0]
                .to_string()
                .contains(file.to_str().unwrap())
        );
    };
    for bytes in [vec![b'x'; 4097], vec![0xff], vec![0]] {
        fs::write(&file, bytes).unwrap();
        refused();
    }
    fs::remove_file(&file).unwrap();
    symlink(&outside, &file).unwrap();
    refused();
    fs::remove_file(&file).unwrap();
    fs::create_dir(&file).unwrap();
    refused();
    fs::remove_dir_all(&dir).unwrap();
    symlink(&home.0, &dir).unwrap();
    fs::write(home.0.join("Mira.txt"), "outside").unwrap();
    refused();
}
