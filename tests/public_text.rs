//! Public text API and build-time catalog regression tests.

use minecraft_fishingbot_manager_for_discord::text::SupportedLanguage;

#[allow(dead_code)]
mod text_build {
    include!("../src/text/build.rs");

    #[test]
    fn additional_languages_keep_translations_and_english_fallback() {
        let english = RegisteredLanguage {
            variant: "English",
            config_name: "ENGLISH",
            file_name: "en_us.toml",
            translations: parse_translations("ENGLISH", "hello = 'Hello {0}'\nbye = 'Goodbye'"),
            is_default: true,
        };
        let other = RegisteredLanguage {
            variant: "Other",
            config_name: "OTHER",
            file_name: "other.toml",
            translations: parse_translations("OTHER", "hello = 'Welcome {0}'"),
            is_default: false,
        };
        let languages = [english, other];
        validate_languages(&languages);
        let generated = generate_macro(&languages, &languages[0]);
        assert_eq!(generated.matches("macro_rules!").count(), 1);
        assert!(generated.contains("#[macro_export]\nmacro_rules! __text"));
        assert!(generated.contains("SupportedLanguage::Other => format!(\"Welcome {0}\""));
        assert!(generated.contains("SupportedLanguage::Other => \"Goodbye\""));
    }

    #[test]
    #[should_panic(expected = "translation placeholder count differs")]
    fn additional_language_must_match_placeholder_count() {
        let languages = [
            RegisteredLanguage {
                variant: "English",
                config_name: "ENGLISH",
                file_name: "en_us.toml",
                translations: parse_translations("ENGLISH", "hello = 'Hello {0}'"),
                is_default: true,
            },
            RegisteredLanguage {
                variant: "Other",
                config_name: "OTHER",
                file_name: "other.toml",
                translations: parse_translations("OTHER", "hello = 'Welcome'"),
                is_default: false,
            },
        ];
        validate_languages(&languages);
    }
}

#[test]
fn supported_languages_and_names_are_stable() {
    assert_eq!(SupportedLanguage::English.to_config_name(), "ENGLISH");
    assert_eq!(
        SupportedLanguage::from_config_name(" unknown ").unwrap_err(),
        "'unknown' is not a supported language. Expected one of: ENGLISH."
    );
}
